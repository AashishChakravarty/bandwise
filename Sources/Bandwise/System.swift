/// Process, interface, network-sweep and login-item helpers used by the app.
import AppKit
import ServiceManagement
import BandwiseCore

/// Holds the parser state for the pseudo-terminal's read handler, which Foundation calls serially.
final class StreamReader: @unchecked Sendable {
    var stream = NettopStream()
}

/// One-time move of history and settings saved while the app was called WifiUsage (bundle
/// `local.wifiusage`). Runs only while the new data folder does not exist, so it never overwrites.
func adoptDataFromOldName(into dir: URL) {
    let files = FileManager.default
    let oldDir = dir.deletingLastPathComponent().appendingPathComponent("WifiUsage")
    guard !files.fileExists(atPath: dir.path), files.fileExists(atPath: oldDir.path) else { return }
    do {
        try files.moveItem(at: oldDir, to: dir)
    } catch {
        return
    }
    let defaults = UserDefaults.standard
    let oldDomain = "local.wifiusage"
    // Compare with saved values only: registered defaults would otherwise hide the old settings.
    let saved = defaults.persistentDomain(forName: Bundle.main.bundleIdentifier ?? "") ?? [:]
    for (key, value) in defaults.persistentDomain(forName: oldDomain) ?? [:] where saved[key] == nil {
        defaults.set(value, forKey: key)
    }
    defaults.removePersistentDomain(forName: oldDomain)
}

func bootTime() -> Int {
    var boot = timeval()
    var size = MemoryLayout<timeval>.size
    return sysctlbyname("kern.boottime", &boot, &size, nil, 0) == 0 ? boot.tv_sec : 0
}

func processPath(_ pid: Int32) -> String? {
    var buffer = [CChar](repeating: 0, count: 4096)
    return proc_pidpath(pid, &buffer, UInt32(buffer.count)) > 0 ? String(cString: buffer) : nil
}

/// Runs a program to completion. Standard error is captured too unless `includeErrors` is false,
/// for tools whose standard output must stay machine-readable.
func shell(_ path: String, _ args: [String], includeErrors: Bool = true) -> (status: Int32, output: String) {
    let process = Process()
    let pipe = Pipe()
    process.executableURL = URL(fileURLWithPath: path)
    process.arguments = args
    process.standardOutput = pipe
    process.standardError = includeErrors ? pipe : FileHandle.nullDevice
    do { try process.run() } catch { return (-1, error.localizedDescription) }
    let data = pipe.fileHandleForReading.readDataToEndOfFile()
    process.waitUntilExit()
    return (process.terminationStatus, String(decoding: data, as: UTF8.self))
}

struct DefaultRoute {
    let interface: String
    let gateway: String
}

/// The interface and router that internet traffic currently leaves through.
func defaultRoute() -> DefaultRoute? {
    var fields: [String: String] = [:]
    for line in shell("/sbin/route", ["-n", "get", "default"]).output.split(separator: "\n") {
        let parts = line.split(separator: ":", maxSplits: 1).map { $0.trimmingCharacters(in: .whitespaces) }
        if parts.count == 2 { fields[parts[0]] = parts[1] }
    }
    guard let interface = fields["interface"], let gateway = fields["gateway"] else { return nil }
    return DefaultRoute(interface: interface, gateway: gateway)
}

/// The interface's IPv4 address and netmask in dotted form.
func ipv4Address(interface: String) -> (ip: String, mask: String)? {
    var list: UnsafeMutablePointer<ifaddrs>?
    guard getifaddrs(&list) == 0 else { return nil }
    defer { freeifaddrs(list) }
    var cursor = list
    while let entry = cursor?.pointee {
        defer { cursor = entry.ifa_next }
        guard String(cString: entry.ifa_name) == interface,
              entry.ifa_addr?.pointee.sa_family == UInt8(AF_INET),
              let address = entry.ifa_addr, let netmask = entry.ifa_netmask
        else { continue }
        return (dotted(address), dotted(netmask))
    }
    return nil
}

private func dotted(_ address: UnsafeMutablePointer<sockaddr>) -> String {
    address.withMemoryRebound(to: sockaddr_in.self, capacity: 1) { pointer in
        var addr = pointer.pointee.sin_addr
        var buffer = [CChar](repeating: 0, count: Int(INET_ADDRSTRLEN))
        inet_ntop(AF_INET, &addr, &buffer, socklen_t(INET_ADDRSTRLEN))
        return String(cString: buffer)
    }
}

/// Reads the ARP table inside this process. macOS grants Local Network access to the app but not to
/// child processes such as `arp`, which see an empty table even when the user has allowed it.
func arpTable() -> [Device] {
    var mib: [Int32] = [CTL_NET, PF_ROUTE, 0, AF_INET, NET_RT_FLAGS, RTF_LLINFO]
    var needed = 0
    guard sysctl(&mib, 6, nil, &needed, nil, 0) == 0, needed > 0 else { return [] }
    // Headroom for entries the sweep adds between sizing and reading.
    var buffer = [UInt8](repeating: 0, count: needed + needed / 2)
    var size = buffer.count
    guard sysctl(&mib, 6, &buffer, &size, nil, 0) == 0 else { return [] }
    return parseArpTable(Array(buffer.prefix(size)))
}

/// The name the local network's DNS (usually the router) gives an address, if any.
func hostName(ip: String) -> String? {
    var address = sockaddr_in()
    address.sin_len = UInt8(MemoryLayout<sockaddr_in>.size)
    address.sin_family = sa_family_t(AF_INET)
    guard inet_pton(AF_INET, ip, &address.sin_addr) == 1 else { return nil }
    var host = [CChar](repeating: 0, count: Int(NI_MAXHOST))
    let result = withUnsafePointer(to: &address) {
        $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
            getnameinfo($0, socklen_t(MemoryLayout<sockaddr_in>.size), &host, socklen_t(host.count), nil, 0, NI_NAMEREQD)
        }
    }
    return result == 0 ? String(cString: host) : nil
}

/// Sends an empty UDP datagram to the discard port of every host so the kernel resolves each one
/// over ARP; devices that answer then appear in `arp -a`. Nothing is listening for replies.
func sweep(_ hosts: [String]) {
    let fd = socket(AF_INET, SOCK_DGRAM, IPPROTO_UDP)
    guard fd >= 0 else { return }
    defer { close(fd) }
    var address = sockaddr_in()
    address.sin_len = UInt8(MemoryLayout<sockaddr_in>.size)
    address.sin_family = sa_family_t(AF_INET)
    address.sin_port = in_port_t(9).bigEndian
    for host in hosts where inet_pton(AF_INET, host, &address.sin_addr) == 1 {
        _ = withUnsafePointer(to: &address) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                sendto(fd, nil, 0, 0, $0, socklen_t(MemoryLayout<sockaddr_in>.size))
            }
        }
    }
}

enum LoginItem {
    static var isEnabled: Bool { SMAppService.mainApp.status == .enabled }

    static func set(_ enabled: Bool) throws {
        if enabled {
            try SMAppService.mainApp.register()
        } else {
            try SMAppService.mainApp.unregister()
        }
    }

    /// True when macOS started the app at login rather than the user opening it.
    static func launchedAtLogin() -> Bool {
        guard let event = NSAppleEventManager.shared().currentAppleEvent else { return false }
        return event.eventID == kAEOpenApplication
            && event.paramDescriptor(forKeyword: keyAEPropData)?.enumCodeValue == keyAELaunchedAsLogInItem
    }
}
