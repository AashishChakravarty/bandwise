//! Address helpers for finding devices on the local network.

use std::net::Ipv4Addr;

/// Every host address on the machine's subnet except its own, for prompting devices into the ARP table.
/// Empty unless the network is private (RFC 1918) and no larger than a /22, so a sweep never reaches
/// the internet or floods a large office network.
pub fn subnet_hosts(ip: &str, mask: &str) -> Vec<String> {
    let (Ok(address), Ok(netmask)) = (ip.parse::<Ipv4Addr>(), mask.parse::<Ipv4Addr>()) else {
        return Vec::new();
    };
    let (address, netmask) = (u32::from(address), u32::from(netmask));
    let is_private =
        address >> 24 == 10 || address >> 20 == (172 << 4 | 1) || address >> 16 == (192 << 8 | 168);
    let size = (!netmask).wrapping_add(1);
    if !is_private || !(4..=1024).contains(&size) {
        return Vec::new();
    }
    let network = address & netmask;
    (1..size - 1)
        .map(|host| network | host)
        .filter(|host| *host != address)
        .map(|host| Ipv4Addr::from(host).to_string())
        .collect()
}
