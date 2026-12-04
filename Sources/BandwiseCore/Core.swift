/// Pure logic for the usage tracker: parsing system tool output, alert rules and the throttle commands. No UI and no I/O.
import Foundation

public struct ProcSample: Equatable {
    public let name: String
    public let pid: Int32
    public let rx: Int64
    public let tx: Int64

    public init(name: String, pid: Int32, rx: Int64, tx: Int64) {
        self.name = name
        self.pid = pid
        self.rx = rx
        self.tx = tx
    }
}

/// Parses `nettop -P -x -J bytes_in,bytes_out` CSV rows of the form `name.pid,rx,tx,`.
public func parseNettop(_ out: String) -> [ProcSample] {
    out.split(separator: "\n").compactMap { line in
        let f = line.split(separator: ",", omittingEmptySubsequences: false)
        guard f.count >= 3,
              let dot = f[0].lastIndex(of: "."),
              let pid = Int32(f[0][f[0].index(after: dot)...]),
              let rx = Int64(f[1]),
              let tx = Int64(f[2])
        else { return nil }
        return ProcSample(name: String(f[0][..<dot]), pid: pid, rx: rx, tx: tx)
    }
}

/// Reads `nettop -d -L 0` output as it streams in and returns each completed block of per-process
/// deltas. The first block is dropped because it holds lifetime totals, not a delta.
public struct NettopStream {
    private var buffer = Data()
    private var block: [ProcSample] = []
    private var headersSeen = 0

    public init() {}

    public mutating func feed(_ data: Data) -> [[ProcSample]] {
        buffer.append(data)
        var completed: [[ProcSample]] = []
        while let newline = buffer.firstIndex(of: 0x0A) {
            let line = String(decoding: buffer[..<newline], as: UTF8.self)
            buffer.removeSubrange(...newline)
            if line.hasPrefix(",") {
                if headersSeen >= 2 { completed.append(block.filter { $0.rx + $0.tx > 0 }) }
                headersSeen += 1
                block = []
            } else {
                block += parseNettop(line)
            }
        }
        return completed
    }
}

/// Names a process after its outermost `.app` bundle so helpers count towards their parent app.
public func appName(path: String?, fallback: String) -> String {
    guard let path else { return fallback }
    let parts = path.split(separator: "/")
    if let bundle = parts.first(where: { $0.hasSuffix(".app") }) {
        return String(bundle.dropLast(4))
    }
    // Tools installed as `<name>/versions/1.2.3` get named after the tool, not the version number.
    let generic: Set<Substring> = ["bin", "sbin", "libexec", "lib", "versions", "Versions", "Current", "MacOS"]
    let named = parts.last { part in part.contains(where: \.isLetter) && !generic.contains(part) }
    return named.map(String.init) ?? fallback
}

public struct Device: Equatable, Identifiable {
    public let name: String
    public let ip: String
    public let mac: String
    public var id: String { mac + ip }

    public init(name: String, ip: String, mac: String) {
        self.name = name
        self.ip = ip
        self.mac = mac
    }
}

/// Parses the kernel's ARP table (`sysctl` with `NET_RT_FLAGS` and `RTF_LLINFO`): one routing message per
/// entry, each a header followed by the IPv4 address and the link-layer address. Keeps real hosts only
/// (no unresolved, broadcast or multicast entries) and stops at the first malformed message.
public func parseArpTable(_ dump: [UInt8]) -> [Device] {
    let header = MemoryLayout<rt_msghdr>.size
    var devices: [Device] = []
    var offset = 0
    while offset + 2 <= dump.count {
        let length = Int(dump[offset]) | Int(dump[offset + 1]) << 8
        guard length > 0, offset + length <= dump.count else { break }
        let start = offset
        offset += length
        let address = start + header
        guard address + 8 <= offset, dump[address + 1] == UInt8(AF_INET) else { continue }
        // Each address is padded to a 4-byte boundary, as the kernel's ROUNDUP does.
        let link = address + (max(Int(dump[address]), 1) + 3) / 4 * 4
        guard link + 8 <= offset, dump[link + 1] == UInt8(AF_LINK) else { continue }
        let macStart = link + 8 + Int(dump[link + 5])
        guard dump[link + 6] == 6, macStart + 6 <= offset else { continue }
        let mac = dump[macStart ..< macStart + 6].map { String(format: "%02x", $0) }.joined(separator: ":")
        guard mac != "ff:ff:ff:ff:ff:ff", dump[address + 4] < 224 else { continue }
        let ip = dump[address + 4 ..< address + 8].map(String.init).joined(separator: ".")
        devices.append(Device(name: "Unknown", ip: ip, mac: mac))
    }
    return devices
}

/// True when usage has reached the limit and no alert was sent yet for this period (a day or month key).
public func alertDue(used: Int64, limitGB: Double, lastAlerted: String, period: String) -> Bool {
    limitGB > 0 && Double(used) >= limitGB * Double(1 << 30) && lastAlerted != period
}

public func formatBytes(_ n: Int64) -> String {
    let units = ["B", "KB", "MB", "GB", "TB"]
    var v = Double(n)
    var i = 0
    while v >= 1024, i < units.count - 1 {
        v /= 1024
        i += 1
    }
    return i == 0 ? "\(n) B" : String(format: v < 100 ? "%.1f %@" : "%.0f %@", v, units[i])
}

/// Whole-Mac bandwidth cap built on macOS's dummynet pipes, confined to its own pf anchor.
public enum Throttle {
    /// Returns nil for input that is not safe to place in a root shell command.
    public static func onScript(iface: String, downMbps: Int, upMbps: Int) -> String? {
        guard iface.range(of: "^[a-z]+[0-9]+$", options: .regularExpression) != nil,
              (1...10_000).contains(downMbps), (1...10_000).contains(upMbps)
        else { return nil }
        return [
            "dnctl pipe 4711 config bw \(downMbps)Mbit/s",
            "dnctl pipe 4712 config bw \(upMbps)Mbit/s",
            "(cat /etc/pf.conf; echo 'dummynet-anchor \"bandwise\"') | pfctl -q -f - 2>/dev/null",
            "printf 'dummynet in on \(iface) all pipe 4711\\ndummynet out on \(iface) all pipe 4712\\n' | pfctl -q -a bandwise -f -",
            "(pfctl -q -E 2>/dev/null || true)",
        ].joined(separator: " && ")
    }

    public static let offScript =
        "pfctl -q -a bandwise -F all 2>/dev/null; pfctl -q -f /etc/pf.conf 2>/dev/null; "
        + "dnctl -q pipe delete 4711; dnctl -q pipe delete 4712; true"

    public static func appleScript(_ shell: String) -> String {
        let escaped = shell
            .replacingOccurrences(of: "\\", with: "\\\\")
            .replacingOccurrences(of: "\"", with: "\\\"")
        return "do shell script \"\(escaped)\" with administrator privileges"
    }
}

/// Names the outermost `.app` bundle containing the executable, used to show the app's icon.
public func appBundlePath(_ path: String?) -> String? {
    guard let path, let range = path.range(of: ".app/") else { return nil }
    return String(path[..<range.lowerBound]) + ".app"
}

/// `yyyy-MM-dd` in the calendar's time zone; the store's day key.
public func dayKey(_ date: Date, calendar: Calendar = .current) -> String {
    let c = calendar.dateComponents([.year, .month, .day], from: date)
    return String(format: "%04d-%02d-%02d", c.year ?? 0, c.month ?? 0, c.day ?? 0)
}

/// `yyyy-MM-dd HH` in the calendar's time zone; the store's hour key.
public func hourKey(_ date: Date, calendar: Calendar = .current) -> String {
    dayKey(date, calendar: calendar) + String(format: " %02d", calendar.component(.hour, from: date))
}

/// A transfer rate, as bytes (`2.4 MB/s`) or as bits the way ISPs advertise speed (`19.2 Mbps`).
public func formatRate(_ bytesPerSecond: Int64, bits: Bool) -> String {
    bits ? formatBits(Double(bytesPerSecond) * 8) : formatBytes(bytesPerSecond) + "/s"
}

/// Bits per second in decimal units, as speed tests and broadband plans quote them.
public func formatBits(_ bitsPerSecond: Double) -> String {
    let units = ["bps", "Kbps", "Mbps", "Gbps"]
    var v = bitsPerSecond
    var i = 0
    while v >= 1000, i < units.count - 1 {
        v /= 1000
        i += 1
    }
    return i == 0 ? String(format: "%.0f bps", v) : String(format: v < 100 ? "%.1f %@" : "%.0f %@", v, units[i])
}

public struct Tick: Equatable {
    public let value: Double
    public let label: String
}

/// Ticks from zero that cover `maxValue` (bytes, or bytes per second) on round numbers of a single unit,
/// so a chart reads "0, 0.5 GB, 1 GB" rather than raw byte counts in mixed units. Bytes use the same
/// binary units as `formatBytes`; with `bits` the values are shown in decimal bit rates like `formatBits`.
public func axisTicks(maxValue: Double, bits: Bool = false, perSecond: Bool = false, count: Int = 4) -> [Tick] {
    let base: Double = bits ? 1000 : 1024
    let units = bits ? ["bps", "Kbps", "Mbps", "Gbps"] : ["B", "KB", "MB", "GB", "TB"].map { perSecond ? $0 + "/s" : $0 }
    let scaled = max(maxValue * (bits ? 8 : 1), 1)
    var unit = 0
    while unit < units.count - 1, pow(base, Double(unit + 1)) <= scaled { unit += 1 }
    let inUnit = scaled / pow(base, Double(unit))
    let rawStep = inUnit / Double(count)
    let magnitude = pow(10, floor(log10(rawStep)))
    var step = [1, 2, 2.5, 5, 10].map { $0 * magnitude }.first { $0 >= rawStep } ?? 10 * magnitude
    if unit == 0 { step = max(step, 1) }
    let steps = Int((inUnit / step).rounded(.up))
    return (0...max(steps, 1)).map { k in
        let amount = Double(k) * step
        let number = amount == amount.rounded() ? String(format: "%.0f", amount) : String(format: "%.1f", amount)
        return Tick(value: amount * pow(base, Double(unit)) / (bits ? 8 : 1),
                        label: k == 0 ? "0" : "\(number) \(units[unit])")
    }
}
