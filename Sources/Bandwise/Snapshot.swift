/// Debug-only visual check: `swift run Bandwise --snapshot <dir>` seeds a throwaway database with
/// demo data, renders the popover, menu bar label and every dashboard page in light and dark mode to
/// PNGs, then quits. AppKit controls (pickers, text fields) render as placeholders in these images.
#if DEBUG
import SwiftUI
import BandwiseCore

@MainActor
enum Snapshot {
    static func run(model: Model, to directory: String) {
        try? FileManager.default.createDirectory(atPath: directory, withIntermediateDirectories: true)
        seed(model)
        for scheme in [ColorScheme.light, .dark] {
            let suffix = scheme == .dark ? "dark" : "light"
            for section in DashboardSection.allCases where section != .settings {
                write(DashboardPage(model: model, section: section).frame(width: 1020), scheme: scheme,
                      to: "\(directory)/\(section.rawValue.replacingOccurrences(of: " ", with: ""))-\(suffix).png")
            }
            write(PopoverView(model: model, live: model.live), scheme: scheme, to: "\(directory)/Popover-\(suffix).png")
            model.costly = "Personal Hotspot or cellular"
            write(PopoverView(model: model, live: model.live), scheme: scheme, to: "\(directory)/PopoverCostly-\(suffix).png")
            write(MenuBarLabel(model: model, live: model.live).padding(4), scheme: scheme,
                  to: "\(directory)/MenuBarCostly-\(suffix).png")
            model.costly = nil
            for style in MenuBarStyle.allCases {
                UserDefaults.standard.set(style.rawValue, forKey: "menuBarStyle")
                write(MenuBarLabel(model: model, live: model.live).padding(4), scheme: scheme,
                      to: "\(directory)/MenuBar-\(style.id.replacingOccurrences(of: " ", with: ""))-\(suffix).png")
            }
        }
        UserDefaults.standard.removeObject(forKey: "menuBarStyle")
        print("Wrote snapshots to \(directory)")
        exit(0)
    }

    private static func write(_ view: some View, scheme: ColorScheme, to path: String) {
        NSAppearance(named: scheme == .dark ? .darkAqua : .aqua)!.performAsCurrentDrawingAppearance {
            let renderer = ImageRenderer(content: view
                .environment(\.colorScheme, scheme)
                .environment(\.snapshotMode, true)
                .background(Color(hex: scheme == .dark ? 0x1E1E1E : 0xECECEC)))
            renderer.scale = 2
            // The renderer's 16-bit extended-range output washes out when saved directly, so flatten to 8-bit sRGB.
            guard let image = renderer.cgImage,
                  let context = CGContext(data: nil, width: image.width, height: image.height, bitsPerComponent: 8,
                                          bytesPerRow: 0, space: CGColorSpace(name: CGColorSpace.sRGB)!,
                                          bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
            else {
                print("Could not render \(path)")
                return
            }
            context.draw(image, in: CGRect(x: 0, y: 0, width: image.width, height: image.height))
            guard let flat = context.makeImage(),
                  let png = NSBitmapImageRep(cgImage: flat).representation(using: .png, properties: [:])
            else {
                print("Could not render \(path)")
                return
            }
            try? png.write(to: URL(fileURLWithPath: path))
        }
    }

    /// Deterministic pseudo-random numbers so every run draws the same demo history.
    private struct Seeded {
        var state: UInt64

        mutating func next() -> Double {
            state = state &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
            return Double(state >> 11) / Double(1 << 53)
        }
    }

    private static func seed(_ model: Model) {
        guard let store = model.store else { return }
        let calendar = Calendar.current
        let now = Date()
        let today = calendar.startOfDay(for: now)
        var random = Seeded(state: 42)
        let apps: [(name: String, path: String, share: Double, upload: Double)] = [
            ("Google Chrome", "/Applications/Google Chrome.app", 0.34, 0.05),
            ("Safari", "/Applications/Safari.app", 0.16, 0.04),
            ("zoom.us", "/Applications/zoom.us.app", 0.13, 0.45),
            ("Music", "/System/Applications/Music.app", 0.11, 0.01),
            ("Slack", "/Applications/Slack.app", 0.07, 0.2),
            ("Dropbox", "/Applications/Dropbox.app", 0.06, 3.0),
            ("softwareupdated", "/usr/libexec/softwareupdated", 0.05, 0.01),
            ("Mail", "/System/Applications/Mail.app", 0.03, 0.3),
        ]
        for app in apps { store.setAppPath(app: app.name, path: app.path) }
        let profile: [Double] = [0.2, 0.1, 0.05, 0.05, 0.05, 0.1, 0.3, 0.6, 0.9, 1.1, 1.2, 1.1,
                                 0.9, 1.0, 1.1, 1.0, 0.9, 1.0, 1.3, 1.6, 1.9, 2.1, 1.6, 0.8]
        for dayOffset in stride(from: -34, through: 0, by: 1) {
            let day = calendar.date(byAdding: .day, value: dayOffset, to: today)!
            let weekend = calendar.isDateInWeekend(day) ? 1.4 : 1.0
            let trend = 1 + Double(dayOffset + 34) / 80
            for hour in 0..<24 {
                let date = calendar.date(byAdding: .hour, value: hour, to: day)!
                guard date <= now else { break }
                let hourBytes = 140e6 * profile[hour] * weekend * trend * (0.6 + random.next() * 0.8)
                let rows = apps.map { app in
                    let rx = hourBytes * app.share * (0.5 + random.next())
                    return (app: app.name, rx: Int64(rx), tx: Int64(rx * app.upload))
                }
                store.addUsage(hour: hourKey(date), rows)
                store.recordPeak(hour: hourKey(date), rx: Int64(hourBytes / 600 * (1 + random.next() * 3)),
                                 tx: Int64(hourBytes / 2000 * (1 + random.next() * 3)))
            }
        }
        let devices: [(Device, Int)] = [
            (Device(name: "router.lan", ip: "192.168.1.1", mac: "02:00:00:00:00:01"), 34),
            (Device(name: "mac.lan", ip: "192.168.1.188", mac: "02:00:00:00:00:02"), 34),
            (Device(name: "Unknown", ip: "192.168.1.20", mac: "02:00:00:00:00:03"), 30),
            (Device(name: "Unknown", ip: "192.168.1.34", mac: "02:00:00:00:00:04"), 21),
            (Device(name: "android-tv.lan", ip: "192.168.1.45", mac: "02:00:00:00:00:05"), 12),
            (Device(name: "Unknown", ip: "192.168.1.61", mac: "02:00:00:00:00:06"), 0),
        ]
        for (device, age) in devices {
            store.recordDevices([device], at: calendar.date(byAdding: .day, value: -age, to: now)!)
        }
        store.recordDevices(devices.prefix(5).filter { $0.0.ip != "192.168.1.34" }.map(\.0), at: now)
        store.setDeviceLabel(mac: "02:00:00:00:00:03", label: "iPhone")
        store.setDeviceLabel(mac: "02:00:00:00:00:04", label: "iPad")
        for index in 0..<12 {
            let date = calendar.date(byAdding: .hour, value: -index * 61, to: now)!
            store.addSpeedTest(SpeedTest(date: date, downBps: (22 + random.next() * 9) * 1e6,
                                         upBps: (17 + random.next() * 7) * 1e6,
                                         latencyMs: 55 + random.next() * 25, rpm: 50 + random.next() * 40))
        }
        let thisHour = hourKey(now)
        store.addUsage(hour: thisHour, [("Dropbox", 40_000_000, 180_000_000), ("Google Chrome", 90_000_000, 6_000_000)],
                       costly: true)
        store.setBudget(AppBudget(app: "Dropbox", period: .day, limitBytes: 300 << 20))
        store.setBudget(AppBudget(app: "Slack", period: .month, limitBytes: 5 << 30))
        model.live.appRates = [
            "Google Chrome": AppRate(app: "Google Chrome", down: 2_400_000, up: 90_000),
            "zoom.us": AppRate(app: "zoom.us", down: 310_000, up: 420_000),
            "Dropbox": AppRate(app: "Dropbox", down: 12_000, up: 650_000),
            "Slack": AppRate(app: "Slack", down: 4_000, up: 1_500),
        ]
        model.reloadAppPaths()
        model.route = DefaultRoute(interface: "en0", gateway: "192.168.1.1")
        model.lastScan = now
        model.live.history = (0..<150).map { index in
            let wave = sin(Double(index) / 9) * 0.5 + 0.7
            return SpeedSample(date: now.addingTimeInterval(Double(index - 150) * 2),
                               down: Int64(2.8e6 * wave * (0.6 + random.next() * 0.6)),
                               up: Int64(0.3e6 * (0.5 + random.next())))
        }
        model.live.down = model.live.history.last!.down
        model.live.up = model.live.history.last!.up
        UserDefaults.standard.set(true, forKey: "speedInBits")
    }
}
#endif
