/// Address helpers for finding devices on the local network.
import Foundation

/// Every host address on the Mac's subnet except its own, for prompting devices into the ARP table.
/// Empty unless the network is private (RFC 1918) and no larger than a /22, so a sweep never reaches
/// the internet or floods a large office network.
public func subnetHosts(ip: String, mask: String) -> [String] {
    guard let address = ipv4(ip), let netmask = ipv4(mask) else { return [] }
    let isPrivate = address >> 24 == 10
        || address >> 20 == (172 << 4 | 1)
        || address >> 16 == (192 << 8 | 168)
    let size = ~netmask &+ 1
    guard isPrivate, (4...1024).contains(size) else { return [] }
    let network = address & netmask
    return (1..<size - 1)
        .map { network | $0 }
        .filter { $0 != address }
        .map { "\($0 >> 24).\($0 >> 16 & 255).\($0 >> 8 & 255).\($0 & 255)" }
}

private func ipv4(_ text: String) -> UInt32? {
    let parts = text.split(separator: ".").compactMap { UInt32($0) }
    guard parts.count == 4, parts.allSatisfy({ $0 < 256 }) else { return nil }
    return parts.reduce(0) { $0 << 8 | $1 }
}
