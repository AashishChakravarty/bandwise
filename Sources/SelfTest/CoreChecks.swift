/// Checks for parsing, formatting, alert and throttle logic.
import Foundation
import BandwiseCore

func parsesNettopRowsAndSkipsHeader() {
    let out = """
    ,bytes_in,bytes_out,
    apsd.383,7608,97021,
    Google Chrome H.3976,22897941,1131796,
    Code Helper (Pl.97948,0,0,
    com.apple.WebKi.512,10,20,
    """
    expect(parseNettop(out) == [
        ProcSample(name: "apsd", pid: 383, rx: 7608, tx: 97021),
        ProcSample(name: "Google Chrome H", pid: 3976, rx: 22_897_941, tx: 1_131_796),
        ProcSample(name: "Code Helper (Pl", pid: 97948, rx: 0, tx: 0),
        ProcSample(name: "com.apple.WebKi", pid: 512, rx: 10, tx: 20),
    ])
}

func streamDropsLifetimeBlockAndHandlesSplitChunks() {
    var stream = NettopStream()
    let header = ",bytes_in,bytes_out,\n"
    expect(stream.feed(Data((header + "a.1,9000,9000,\n" + header + "a.1,50,").utf8)).isEmpty)
    let blocks = stream.feed(Data(("5,\nidle.2,0,0,\n" + header + "a.1,7,0,\n" + header).utf8))
    expect(blocks == [
        [ProcSample(name: "a", pid: 1, rx: 50, tx: 5)],
        [ProcSample(name: "a", pid: 1, rx: 7, tx: 0)],
    ])

    var crlf = NettopStream()
    let crlfHeader = ",bytes_in,bytes_out,\r\n"
    let crlfBlocks = crlf.feed(Data((crlfHeader + "a.1,1,1,\r\n" + crlfHeader + "b.2,3,4,\r\n" + crlfHeader).utf8))
    expect(crlfBlocks == [[ProcSample(name: "b", pid: 2, rx: 3, tx: 4)]])
}

func appNameFoldsHelpersIntoOutermostBundle() {
    let helper = "/Applications/Google Chrome.app/Contents/Frameworks/Google Chrome Framework.framework/Helpers/Google Chrome Helper.app/Contents/MacOS/Google Chrome Helper"
    expect(appName(path: helper, fallback: "Google Chrome H") == "Google Chrome")
    expect(appName(path: "/usr/libexec/apsd", fallback: "apsd") == "apsd")
    expect(appName(path: nil, fallback: "mystery") == "mystery")
    expect(appName(path: "/Users/x/.local/share/claude/versions/2.1.336", fallback: "2.1.336") == "claude")
    expect(appName(path: "/opt/tool/bin/1.0", fallback: "1.0") == "tool")
}

/// One entry as the kernel's ARP dump lays it out: routing header, IPv4 address, link-layer address.
private func arpMessage(ip: [UInt8], mac: [UInt8]) -> [UInt8] {
    let header = MemoryLayout<rt_msghdr>.size
    var address = [UInt8](repeating: 0, count: 16)
    address[0] = 16
    address[1] = UInt8(AF_INET)
    address.replaceSubrange(4..<8, with: ip)
    let name = Array("en0".utf8)
    var link = [UInt8](repeating: 0, count: 8) + name + mac
    link[0] = UInt8(link.count)
    link[1] = UInt8(AF_LINK)
    link[5] = UInt8(name.count)
    link[6] = UInt8(mac.count)
    while link.count % 4 != 0 { link.append(0) }
    let length = header + address.count + link.count
    var message = [UInt8](repeating: 0, count: header)
    message[0] = UInt8(length & 255)
    message[1] = UInt8(length >> 8)
    return message + address + link
}

func parsesKernelArpTableAndDropsBroadcastAndIncomplete() {
    let dump = arpMessage(ip: [192, 168, 1, 1], mac: [2, 0, 0, 0, 0, 1])
        + arpMessage(ip: [192, 168, 1, 20], mac: [2, 0, 0, 0, 0, 0x2B])
        + arpMessage(ip: [192, 168, 1, 77], mac: [])
        + arpMessage(ip: [192, 168, 1, 255], mac: [255, 255, 255, 255, 255, 255])
        + arpMessage(ip: [224, 0, 0, 251], mac: [1, 0, 0x5E, 0, 0, 0xFB])
    expect(parseArpTable(dump) == [
        Device(name: "Unknown", ip: "192.168.1.1", mac: "02:00:00:00:00:01"),
        Device(name: "Unknown", ip: "192.168.1.20", mac: "02:00:00:00:00:2b"),
    ])
    expect(parseArpTable([]).isEmpty)
    expect(parseArpTable([200, 0, 1]).isEmpty)
    expect(parseArpTable(Array(dump.prefix(dump.count - 3))).count == 2)
}

func alertFiresOncePerPeriodAndOnlyWithALimit() {
    let gb: Int64 = 1 << 30
    expect(alertDue(used: 5 * gb, limitGB: 5, lastAlerted: "", period: "2026-12-04"))
    expect(!alertDue(used: 5 * gb, limitGB: 5, lastAlerted: "2026-12-04", period: "2026-12-04"))
    expect(!alertDue(used: 4 * gb, limitGB: 5, lastAlerted: "", period: "2026-12-04"))
    expect(!alertDue(used: 99 * gb, limitGB: 0, lastAlerted: "", period: "2026-12-04"))
}

func throttleScriptRejectsUnsafeInput() {
    expect(Throttle.onScript(iface: "en0; rm -rf /", downMbps: 10, upMbps: 5) == nil)
    expect(Throttle.onScript(iface: "en0", downMbps: 0, upMbps: 5) == nil)
    let script = Throttle.onScript(iface: "en0", downMbps: 10, upMbps: 5)
    expect(script?.contains("bw 10Mbit/s") == true)
    expect(script?.contains("on en0") == true)
}

func appleScriptEscapesQuotesAndBackslashes() {
    expect(Throttle.appleScript(#"echo "a\n""#)
        == #"do shell script "echo \"a\\n\"" with administrator privileges"#)
}

func formatsBytes() {
    expect(formatBytes(0) == "0 B")
    expect(formatBytes(1536) == "1.5 KB")
    expect(formatBytes(250 * 1024 * 1024) == "250 MB")
    expect(formatBytes(3 * (1 << 30) + (1 << 29)) == "3.5 GB")
}

/// Needs the network: downloads 5 MB and checks the interface counters saw at least that much.
func interfaceCountersSeeARealDownload() throws {
    let bytes = 5_000_000
    var request = URLRequest(url: URL(string: "https://speed.cloudflare.com/__down?bytes=\(bytes)")!)
    request.setValue("Mozilla/5.0", forHTTPHeaderField: "User-Agent")
    let before = interfaceCounters()
    let done = DispatchSemaphore(value: 0)
    var received = 0
    URLSession.shared.dataTask(with: request) { data, _, _ in
        received = data?.count ?? 0
        done.signal()
    }.resume()
    done.wait()
    let after = interfaceCounters()
    expect(received == bytes)
    expect(Int(after.rx &- before.rx) >= bytes)
}

func keysUseTheCalendarsLocalTime() {
    var calendar = Calendar(identifier: .gregorian)
    calendar.timeZone = TimeZone(identifier: "Asia/Kolkata")!
    let date = calendar.date(from: DateComponents(year: 2026, month: 12, day: 4, hour: 21, minute: 15))!
    expect(dayKey(date, calendar: calendar) == "2026-12-04")
    expect(hourKey(date, calendar: calendar) == "2026-12-04 21")
    calendar.timeZone = TimeZone(identifier: "UTC")!
    expect(hourKey(date, calendar: calendar) == "2026-12-04 15")
}

func formatsRatesInBytesAndBits() {
    expect(formatRate(0, bits: false) == "0 B/s")
    expect(formatRate(1536, bits: false) == "1.5 KB/s")
    expect(formatRate(100, bits: true) == "800 bps")
    expect(formatRate(1_500, bits: true) == "12.0 Kbps")
    expect(formatRate(31_250_000, bits: true) == "250 Mbps")
    expect(formatBits(27_342_444) == "27.3 Mbps")
    expect(formatBits(1_200_000_000) == "1.2 Gbps")
}

func bundlePathIsTheOutermostApp() {
    let helper = "/Applications/Google Chrome.app/Contents/Frameworks/Google Chrome Framework.framework/Helpers/Google Chrome Helper.app/Contents/MacOS/Google Chrome Helper"
    expect(appBundlePath(helper) == "/Applications/Google Chrome.app")
    expect(appBundlePath("/usr/libexec/apsd") == nil)
    expect(appBundlePath(nil) == nil)
}

func subnetHostsOnlyForSmallPrivateNetworks() {
    let home = subnetHosts(ip: "192.168.1.188", mask: "255.255.255.0")
    expect(home.count == 253)
    expect(home.first == "192.168.1.1")
    expect(home.last == "192.168.1.254")
    expect(!home.contains("192.168.1.188"))
    expect(subnetHosts(ip: "192.168.1.10", mask: "255.255.252.0").count == 1021)
    expect(subnetHosts(ip: "172.20.3.4", mask: "255.255.255.0").count == 253)
    expect(subnetHosts(ip: "10.0.0.5", mask: "255.255.0.0").isEmpty)
    expect(subnetHosts(ip: "8.8.8.8", mask: "255.255.255.0").isEmpty)
    expect(subnetHosts(ip: "garbage", mask: "255.255.255.0").isEmpty)
}

func parsesNetworkQualityJSON() {
    let date = Date(timeIntervalSince1970: 1_796_000_000)
    let json = #"{"dl_throughput": 27342444, "ul_throughput": 22085920, "base_rtt": 67.6, "responsiveness": 55.05, "interface_name": "en0"}"#
    expect(parseSpeedTest(Data(json.utf8), date: date)
        == SpeedTest(date: date, downBps: 27_342_444, upBps: 22_085_920, latencyMs: 67.6, rpm: 55.05))
    expect(parseSpeedTest(Data(#"{"ul_throughput": 1}"#.utf8), date: date) == nil)
    expect(parseSpeedTest(Data("not json".utf8), date: date) == nil)
}

func axisTicksLandOnRoundNumbersOfOneUnit() {
    let gb = Double(1 << 30)
    let mb = Double(1 << 20)
    let gigabytes = axisTicks(maxValue: 1.9 * gb)
    expect(gigabytes.map(\.label) == ["0", "0.5 GB", "1 GB", "1.5 GB", "2 GB"])
    expect(gigabytes.last?.value == 2 * gb)
    expect(axisTicks(maxValue: 95.4 * mb).map(\.label) == ["0", "25 MB", "50 MB", "75 MB", "100 MB"])
    expect(axisTicks(maxValue: 286 * mb).map(\.label) == ["0", "100 MB", "200 MB", "300 MB"])
    expect(axisTicks(maxValue: 3 * mb, perSecond: true).map(\.label) == ["0", "1 MB/s", "2 MB/s", "3 MB/s"])
    let megabits = axisTicks(maxValue: 4_000_000, bits: true)
    expect(megabits.map(\.label) == ["0", "10 Mbps", "20 Mbps", "30 Mbps", "40 Mbps"])
    expect(megabits.last?.value == 5_000_000)
    expect(axisTicks(maxValue: 0).map(\.label) == ["0", "1 B"])
}

func budgetsAlertOncePerPeriod() {
    let gb: Int64 = 1 << 30
    let budgets = [
        AppBudget(app: "Dropbox", period: .day, limitBytes: 2 * gb),
        AppBudget(app: "Steam", period: .month, limitBytes: 50 * gb, alertedFor: "2026-12"),
        AppBudget(app: "Zoom", period: .day, limitBytes: 1 * gb, alertedFor: "2026-12-03"),
        AppBudget(app: "Slack", period: .day, limitBytes: 1 * gb),
    ]
    let passed = budgetsPassed(budgets, today: ["Dropbox": 3 * gb, "Zoom": gb, "Slack": gb - 1],
                               month: ["Steam": 60 * gb], day: "2026-12-04")
    expect(passed.map(\.budget.app) == ["Dropbox", "Zoom"])
    expect(passed.map(\.used) == [3 * gb, gb])
    expect(passed.map(\.periodKey) == ["2026-12-04", "2026-12-04"])
}
