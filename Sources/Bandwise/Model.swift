/// App state: samples live speed and per-app traffic, stores history, and answers the views' queries.
import AppKit
import Network
import UserNotifications
import BandwiseCore

enum Period: String, CaseIterable, Identifiable {
    case today = "Today"
    case week = "7 Days"
    case thirtyDays = "30 Days"
    case month = "This Month"

    var id: String { rawValue }
}

enum DashboardSection: String, CaseIterable, Identifiable {
    case overview = "Overview"
    case apps = "Apps"
    case activity = "Activity"
    case devices = "Devices"
    case speedTest = "Speed Test"
    case settings = "Settings"

    var id: String { rawValue }

    var symbol: String {
        switch self {
        case .overview: "gauge.with.dots.needle.67percent"
        case .apps: "square.grid.2x2"
        case .activity: "chart.bar.xaxis"
        case .devices: "laptopcomputer.and.iphone"
        case .speedTest: "speedometer"
        case .settings: "gearshape"
        }
    }
}

struct SpeedSample: Identifiable {
    let date: Date
    let down: Int64
    let up: Int64
    var id: Date { date }
}

/// An app's current download and upload rate in bytes per second.
struct AppRate {
    let app: String
    let down: Int64
    let up: Int64
}

struct HeatCell: Identifiable {
    let weekday: Int
    let hour: Int
    let bytes: Int64
    var id: Int { weekday * 24 + hour }
}

/// Live throughput, published separately so the dashboard's history queries do not rerun every sample.
@MainActor
final class Live: ObservableObject {
    @Published var down: Int64 = 0
    @Published var up: Int64 = 0
    @Published var history: [SpeedSample] = []
    /// Rates over the last per-app sample, by app; apps without traffic are absent.
    @Published var appRates: [String: AppRate] = [:]

    /// The busiest apps right now, fastest first.
    func topApps(_ count: Int) -> [AppRate] {
        Array(appRates.values.sorted { $0.down + $0.up > $1.down + $1.up }.prefix(count))
    }
}

@MainActor
final class Model: ObservableObject {
    static let shared = Model()

    let live = Live()
    let store: Store?
    /// Bumped whenever stored history changes so views re-query.
    @Published private(set) var revision = 0
    @Published var section: DashboardSection = .overview
    // pf and dummynet rules do not survive a reboot, so a state saved during an earlier boot is stale.
    @Published var throttleOn = UserDefaults.standard.bool(forKey: "throttleOn")
        && UserDefaults.standard.integer(forKey: "throttleBoot") == bootTime()
    @Published var error: String?
    @Published var speedTestRunning = false
    @Published var scanning = false
    @Published var lastScan: Date?
    @Published var route: DefaultRoute?
    /// Why the current connection is costly (hotspot, cellular, Low Data Mode), or nil when it is not.
    @Published var costly: String?
    /// macOS returns an empty ARP table until the user allows Bandwise under Local Network.
    @Published var localNetworkBlocked = false

    let isSnapshot: Bool
    private let interval = 2.0
    private let historyLength = 150
    private var lastCounters: (rx: UInt32, tx: UInt32)?
    private var peakHour = ""
    private var peak: (rx: Int64, tx: Int64) = (0, 0)
    private var knownApps: [String: String] = [:]
    private var icons: [String: NSImage] = [:]
    private var timers: [Timer] = []
    private let nettop = Process()
    private var nettopOutput: FileHandle?
    private let nettopInput = Pipe()
    private var openWindow: (() -> Void)?
    private var openRequested = false
    private let appInterval = 2.0
    private let pathMonitor = NWPathMonitor()

    private init() {
        UserDefaults.standard.register(defaults: [
            "speedInBits": true, "scanDevices": true, "menuBarStyle": MenuBarStyle.stacked.rawValue,
            "throttleDownMbps": 10, "throttleUpMbps": 5,
        ])
        isSnapshot = CommandLine.arguments.contains("--snapshot")
        let path: String
        if isSnapshot {
            path = NSTemporaryDirectory() + "bandwise-snapshot-\(UUID().uuidString).sqlite"
        } else {
            let dir = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
                .appendingPathComponent("Bandwise")
            adoptDataFromOldName(into: dir)
            try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
            path = dir.appendingPathComponent("usage.sqlite").path
        }
        do {
            store = try Store(path: path)
        } catch {
            store = nil
            self.error = "History is off: \(error)"
        }
        knownApps = store?.appPaths() ?? [:]
        guard !isSnapshot else { return }

        if Bundle.main.bundleIdentifier != nil {
            UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound]) { _, _ in }
        }
        startNettop()
        timers = [
            Timer.scheduledTimer(withTimeInterval: interval, repeats: true) { [weak self] _ in
                Task { @MainActor in self?.tick() }
            },
            Timer.scheduledTimer(withTimeInterval: 300, repeats: true) { [weak self] _ in
                Task { @MainActor in self?.scanIfEnabled() }
            },
        ]
        scanIfEnabled()
        pathMonitor.pathUpdateHandler = { [weak self] path in
            let reason: String? = path.isConstrained ? "Low Data Mode"
                : path.isExpensive ? "Personal Hotspot or cellular" : nil
            Task { @MainActor in self?.costly = reason }
        }
        pathMonitor.start(queue: DispatchQueue(label: "bandwise.path"))
    }

    // MARK: - Window routing

    /// Called by a view that can open windows; opens the dashboard if one was requested earlier.
    func setWindowOpener(_ open: @escaping () -> Void) {
        openWindow = open
        if openRequested {
            openRequested = false
            showDashboard()
        }
    }

    func showDashboard(_ section: DashboardSection? = nil) {
        if let section { self.section = section }
        guard let openWindow else {
            openRequested = true
            return
        }
        openWindow()
        NSApp.activate()
    }

    // MARK: - Sampling

    private func tick() {
        let now = interfaceCounters()
        defer { lastCounters = now }
        guard let last = lastCounters else { return }
        // Wrapping subtraction: the kernel's interface counters are 32-bit and roll over at 4 GB.
        let down = Int64(Double(now.rx &- last.rx) / interval)
        let up = Int64(Double(now.tx &- last.tx) / interval)
        live.down = down
        live.up = up
        live.history.append(SpeedSample(date: Date(), down: down, up: up))
        if live.history.count > historyLength { live.history.removeFirst(live.history.count - historyLength) }

        let hour = hourKey(Date())
        if hour != peakHour {
            peakHour = hour
            peak = (0, 0)
        }
        if down > peak.rx || up > peak.tx {
            peak = (max(peak.rx, down), max(peak.tx, up))
            store?.recordPeak(hour: hour, rx: peak.rx, tx: peak.tx)
        }
    }

    private func startNettop() {
        // nettop buffers its output when writing to a pipe, so it gets a pseudo-terminal instead.
        var primary: Int32 = 0
        var replica: Int32 = 0
        guard openpty(&primary, &replica, nil, nil, nil) == 0 else {
            error = "Could not start per-app tracking (openpty failed)."
            return
        }
        let output = FileHandle(fileDescriptor: primary, closeOnDealloc: true)
        nettopOutput = output
        let replicaHandle = FileHandle(fileDescriptor: replica, closeOnDealloc: true)
        // nettop busy-loops at full CPU once its stdin hits end-of-file, and it outlives a crashed app.
        // The shell watches our pipe instead: when this app exits for any reason the pipe closes,
        // `cat` returns and nettop is killed.
        nettop.executableURL = URL(fileURLWithPath: "/bin/sh")
        nettop.arguments = ["-c", "exec 3<&0; /usr/bin/nettop \"$@\" <&3 & n=$!; cat >/dev/null; kill $n",
                            "sh", "-P", "-x", "-d", "-L", "0", "-s", String(Int(appInterval)), "-t", "wifi", "-t", "wired",
                            "-J", "bytes_in,bytes_out"]
        nettop.standardOutput = replicaHandle
        nettop.standardError = FileHandle.nullDevice
        nettop.standardInput = nettopInput
        let reader = StreamReader()
        output.readabilityHandler = { [weak self] handle in
            let data = handle.availableData
            guard !data.isEmpty else {
                handle.readabilityHandler = nil
                Task { @MainActor in self?.error = "Per-app tracking stopped; quit and reopen the app." }
                return
            }
            for block in reader.stream.feed(data) {
                Task { @MainActor in self?.ingest(block) }
            }
        }
        do {
            try nettop.run()
            try? replicaHandle.close()
        } catch {
            self.error = "Could not start nettop: \(error.localizedDescription)"
        }
    }

    func stop() {
        try? nettopInput.fileHandleForWriting.close()
    }

    private func ingest(_ deltas: [ProcSample]) {
        guard let store else { return }
        var perApp: [String: (rx: Int64, tx: Int64)] = [:]
        for d in deltas {
            let path = processPath(d.pid)
            let name = appName(path: path, fallback: d.name)
            perApp[name, default: (0, 0)].rx += d.rx
            perApp[name, default: (0, 0)].tx += d.tx
            if let iconPath = appBundlePath(path) ?? path, knownApps[name] != iconPath {
                knownApps[name] = iconPath
                store.setAppPath(app: name, path: iconPath)
            }
        }
        live.appRates = Dictionary(uniqueKeysWithValues: perApp.map { app, bytes in
            (app, AppRate(app: app, down: Int64(Double(bytes.rx) / appInterval), up: Int64(Double(bytes.tx) / appInterval)))
        })
        guard !perApp.isEmpty else { return }
        store.addUsage(hour: hourKey(Date()), perApp.map { ($0.key, $0.value.rx, $0.value.tx) }, costly: costly != nil)
        revision += 1
        checkAlerts()
    }

    // MARK: - Queries

    func range(_ period: Period, now: Date = Date()) -> (from: String, to: String) {
        let calendar = Calendar.current
        let tomorrow = dayKey(calendar.date(byAdding: .day, value: 1, to: now)!)
        func daysAgo(_ n: Int) -> String { dayKey(calendar.date(byAdding: .day, value: -n, to: now)!) }
        switch period {
        case .today: return (dayKey(now), tomorrow)
        case .week: return (daysAgo(6), tomorrow)
        case .thirtyDays: return (daysAgo(29), tomorrow)
        case .month: return (String(dayKey(now).prefix(8)) + "01", tomorrow)
        }
    }

    func apps(_ period: Period, costlyOnly: Bool = false) -> [AppUsage] {
        let r = range(period)
        return store?.usageByApp(from: r.from, to: r.to, costlyOnly: costlyOnly) ?? []
    }

    // MARK: - Budgets

    func budgets() -> [AppBudget] { store?.budgets() ?? [] }

    func setBudget(_ budget: AppBudget) {
        store?.setBudget(budget)
        revision += 1
        checkAlerts()
    }

    func removeBudget(app: String) {
        store?.removeBudget(app: app)
        revision += 1
    }

    /// Bytes an app used in its budget's current period (today or this month).
    func usage(of budget: AppBudget) -> Int64 {
        apps(budget.period == .day ? .today : .month).first { $0.app == budget.app }?.total ?? 0
    }

    func total(_ period: Period) -> (rx: Int64, tx: Int64) {
        let r = range(period)
        return sum(store?.totals(by: .day, from: r.from, to: r.to) ?? [])
    }

    /// One entry per day for the last `days` days, zero-filled, oldest first.
    func daily(days: Int, app: String? = nil) -> [(date: Date, rx: Int64, tx: Int64)] {
        let calendar = Calendar.current
        let today = calendar.startOfDay(for: Date())
        let start = calendar.date(byAdding: .day, value: -(days - 1), to: today)!
        let rows = store?.totals(by: .day, from: dayKey(start), app: app) ?? []
        let byKey = Dictionary(rows.map { ($0.key, $0) }, uniquingKeysWith: { $1 })
        return (0..<days).map { offset in
            let date = calendar.date(byAdding: .day, value: offset, to: start)!
            let row = byKey[dayKey(date)]
            return (date, row?.rx ?? 0, row?.tx ?? 0)
        }
    }

    /// 24 hourly entries for the given day, zero-filled.
    func hourly(on day: Date, app: String? = nil) -> [(date: Date, rx: Int64, tx: Int64)] {
        let calendar = Calendar.current
        let start = calendar.startOfDay(for: day)
        let next = calendar.date(byAdding: .day, value: 1, to: start)!
        let rows = store?.totals(by: .hour, from: dayKey(start), to: dayKey(next), app: app) ?? []
        let byKey = Dictionary(rows.map { ($0.key, $0) }, uniquingKeysWith: { $1 })
        return (0..<24).map { hour in
            let date = calendar.date(byAdding: .hour, value: hour, to: start)!
            let row = byKey[hourKey(date)]
            return (date, row?.rx ?? 0, row?.tx ?? 0)
        }
    }

    /// Peak download and upload rates per hour on the given day, hours without data omitted.
    func peaks(on day: Date) -> [(date: Date, rx: Int64, tx: Int64)] {
        let calendar = Calendar.current
        let start = calendar.startOfDay(for: day)
        let next = calendar.date(byAdding: .day, value: 1, to: start)!
        return (store?.peaks(from: dayKey(start), to: dayKey(next)) ?? []).compactMap { row in
            guard let hour = Int(row.key.suffix(2)) else { return nil }
            return (calendar.date(byAdding: .hour, value: hour, to: start)!, row.rx, row.tx)
        }
    }

    /// Usage summed by weekday and hour over the last `weeks` weeks.
    func heatmap(weeks: Int) -> [HeatCell] {
        let calendar = Calendar.current
        let start = calendar.date(byAdding: .day, value: -(weeks * 7 - 1), to: calendar.startOfDay(for: Date()))!
        var cells: [Int: Int64] = [:]
        for row in store?.totals(by: .hour, from: dayKey(start)) ?? [] {
            guard let date = dateFromHourKey(row.key) else { continue }
            let weekday = calendar.component(.weekday, from: date)
            let hour = calendar.component(.hour, from: date)
            cells[weekday * 24 + hour, default: 0] += row.total
        }
        return (1...7).flatMap { weekday in
            (0..<24).map { HeatCell(weekday: weekday, hour: $0, bytes: cells[weekday * 24 + $0] ?? 0) }
        }
    }

    func insights() -> [Insight] {
        let calendar = Calendar.current
        let now = Date()
        let monthStart = calendar.dateInterval(of: .month, for: now)!.start
        let twoWeeksAgo = calendar.date(byAdding: .day, value: -15, to: now)!
        let from = dayKey(min(monthStart, twoWeeksAgo))
        let weekAgo = dayKey(calendar.date(byAdding: .day, value: -7, to: now)!)
        let input = InsightInput(
            now: now,
            daily: store?.totals(by: .day, from: from) ?? [],
            hourly: store?.totals(by: .hour, from: weekAgo) ?? [],
            appsToday: apps(.today),
            appsWeek: apps(.week),
            monthlyLimitGB: UserDefaults.standard.double(forKey: "monthlyLimitGB"),
            newDevices: newDeviceCount())
        return makeInsights(input)
    }

    /// Devices first seen in the last day, once there is more than a day of device history.
    func newDeviceCount() -> Int {
        let all = devices()
        let dayAgo = Date().addingTimeInterval(-86_400)
        guard let oldest = all.map(\.firstSeen).min(), oldest < dayAgo else { return 0 }
        return all.filter { $0.firstSeen >= dayAgo }.count
    }

    func reloadAppPaths() {
        knownApps = store?.appPaths() ?? [:]
        icons = [:]
    }

    func devices() -> [SeenDevice] { store?.devices() ?? [] }
    func speedTests() -> [SpeedTest] { store?.speedTests() ?? [] }

    func icon(for app: String) -> NSImage {
        if let cached = icons[app] { return cached }
        let image: NSImage
        if let path = knownApps[app], FileManager.default.fileExists(atPath: path) {
            image = NSWorkspace.shared.icon(forFile: path)
        } else {
            image = NSImage(systemSymbolName: "terminal", accessibilityDescription: nil) ?? NSImage()
        }
        icons[app] = image
        return image
    }

    private func sum(_ rows: [UsageTotal]) -> (rx: Int64, tx: Int64) {
        rows.reduce((0, 0)) { ($0.0 + $1.rx, $0.1 + $1.tx) }
    }

    private func dateFromHourKey(_ key: String) -> Date? {
        let parts = key.split(whereSeparator: { $0 == "-" || $0 == " " }).compactMap { Int($0) }
        guard parts.count == 4 else { return nil }
        return Calendar.current.date(from: DateComponents(year: parts[0], month: parts[1], day: parts[2], hour: parts[3]))
    }

    // MARK: - Devices

    private func scanIfEnabled() {
        if UserDefaults.standard.bool(forKey: "scanDevices") { scanDevices() }
    }

    /// Prompts every host on the subnet into the ARP table, then records what answered.
    func scanDevices() {
        guard !scanning, !isSnapshot else { return }
        scanning = true
        Task.detached {
            let route = defaultRoute()
            if let route, let address = ipv4Address(interface: route.interface) {
                sweep(subnetHosts(ip: address.ip, mask: address.mask))
                try? await Task.sleep(for: .seconds(2))
            }
            let found = arpTable().map {
                Device(name: hostName(ip: $0.ip) ?? $0.name, ip: $0.ip, mac: $0.mac)
            }
            await MainActor.run {
                self.route = route
                // With a router present the table is never empty, unless macOS hides it for lack of permission.
                self.localNetworkBlocked = found.isEmpty && route != nil
                self.store?.recordDevices(found, at: Date())
                self.lastScan = Date()
                self.scanning = false
                self.revision += 1
            }
        }
    }

    func renameDevice(mac: String, to label: String) {
        store?.setDeviceLabel(mac: mac, label: label)
        revision += 1
    }

    // MARK: - Speed test

    func runSpeedTest() {
        guard !speedTestRunning else { return }
        speedTestRunning = true
        Task.detached {
            let result = shell("/usr/bin/networkQuality", ["-c", "-M", "20"], includeErrors: false)
            let test = parseSpeedTest(Data(result.output.utf8), date: Date())
            await MainActor.run {
                if let test {
                    self.store?.addSpeedTest(test)
                    self.error = nil
                } else {
                    self.error = "The speed test did not finish. Check the connection and try again."
                }
                self.speedTestRunning = false
                self.revision += 1
            }
        }
    }

    // MARK: - Throttle

    func setThrottle(_ on: Bool, downMbps: Int, upMbps: Int) {
        Task.detached {
            let iface = defaultRoute()?.interface ?? ""
            guard let script = on
                ? Throttle.onScript(iface: iface, downMbps: downMbps, upMbps: upMbps)
                : Throttle.offScript
            else {
                await MainActor.run { self.error = "Speed limits must be between 1 and 10000 Mbps." }
                return
            }
            let result = shell("/usr/bin/osascript", ["-e", Throttle.appleScript(script)])
            await MainActor.run {
                if result.status == 0 {
                    self.throttleOn = on
                    UserDefaults.standard.set(on, forKey: "throttleOn")
                    UserDefaults.standard.set(bootTime(), forKey: "throttleBoot")
                    self.error = nil
                } else {
                    self.error = "Speed limit not changed: \(result.output.trimmingCharacters(in: .whitespacesAndNewlines))"
                }
            }
        }
    }

    // MARK: - Alerts

    private func checkAlerts() {
        let defaults = UserDefaults.standard
        let today = dayKey(Date())
        let checks = [
            ("daily", today, total(.today), "Daily"),
            ("monthly", String(today.prefix(7)), total(.month), "Monthly"),
        ]
        for (key, periodKey, used, label) in checks {
            let limit = defaults.double(forKey: "\(key)LimitGB")
            let alertedKey = "\(key)Alerted"
            guard alertDue(used: used.rx + used.tx, limitGB: limit,
                           lastAlerted: defaults.string(forKey: alertedKey) ?? "", period: periodKey)
            else { continue }
            defaults.set(periodKey, forKey: alertedKey)
            notify("\(label) usage on this Mac reached \(formatBytes(used.rx + used.tx)) (limit \(limit) GB).")
        }

        guard let store else { return }
        let budgets = store.budgets()
        guard !budgets.isEmpty else { return }
        func totals(_ period: Period) -> [String: Int64] {
            Dictionary(apps(period).map { ($0.app, $0.total) }, uniquingKeysWith: +)
        }
        for passed in budgetsPassed(budgets, today: totals(.today), month: totals(.month), day: today) {
            store.markBudgetAlerted(app: passed.budget.app, periodKey: passed.periodKey)
            let when = passed.budget.period == .day ? "today" : "this month"
            notify("\(passed.budget.app) used \(formatBytes(passed.used)) \(when), over its \(formatBytes(passed.budget.limitBytes)) budget.")
        }
    }

    private func notify(_ body: String) {
        guard Bundle.main.bundleIdentifier != nil else { return }
        let content = UNMutableNotificationContent()
        content.title = "Bandwise"
        content.body = body
        UNUserNotificationCenter.current().add(
            UNNotificationRequest(identifier: UUID().uuidString, content: content, trigger: nil))
    }
}
