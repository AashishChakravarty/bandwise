/// Reads live byte counters from the kernel.
import Foundation

/// Sums received and sent bytes over the Ethernet/Wi-Fi interfaces.
// shortcut: counts every `en*` interface, upgrade to the default-route interface if a VPN or bridge skews it.
public func interfaceCounters() -> (rx: UInt32, tx: UInt32) {
    var rx: UInt32 = 0
    var tx: UInt32 = 0
    var list: UnsafeMutablePointer<ifaddrs>?
    guard getifaddrs(&list) == 0 else { return (0, 0) }
    defer { freeifaddrs(list) }
    var cursor = list
    while let entry = cursor?.pointee {
        if entry.ifa_addr?.pointee.sa_family == UInt8(AF_LINK),
           String(cString: entry.ifa_name).hasPrefix("en"),
           let data = entry.ifa_data {
            let counters = data.assumingMemoryBound(to: if_data.self).pointee
            rx &+= counters.ifi_ibytes
            tx &+= counters.ifi_obytes
        }
        cursor = entry.ifa_next
    }
    return (rx, tx)
}
