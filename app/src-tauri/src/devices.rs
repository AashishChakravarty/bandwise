//! The Devices screen's data: everything seen on the local network with its name, online state and
//! first and last sighting. On macOS it also runs the scan that finds them.

use bandwise_core::{SeenDevice, Store};
use chrono::{DateTime, TimeZone};
use serde::Serialize;

use crate::charts::text;

const MAX_LABEL_BYTES: usize = 255;
// A device counts as online if the latest scan saw it, allowing for the scan's own duration.
const SCAN_SLACK_SECS: f64 = 60.0;
// Before the first scan of this run, a device seen in the last ten minutes counts as online.
const RECENT_SECS: f64 = 600.0;

/// What the latest scan found out about the network itself.
#[derive(Debug, Default, Clone)]
pub struct Network {
    pub scanning: bool,
    /// When the latest scan finished, in seconds since the Unix epoch.
    pub last_scan: Option<f64>,
    /// macOS returns an empty ARP table until the user allows Bandwise under Local Network.
    pub blocked: bool,
    pub gateway: Option<String>,
    pub own_ip: Option<String>,
}

/// One device in the list.
#[derive(Debug, Serialize)]
pub struct Row {
    pub mac: String,
    pub name: String,
    /// The name the user gave it, or empty; the rename field starts from this.
    pub label: String,
    pub badge: Option<&'static str>,
    /// The SF Symbol for the kind of device, guessed from its name.
    pub symbol: &'static str,
    pub online: bool,
    pub ip: String,
    pub first_seen_text: String,
    pub last_seen_text: String,
}

/// Everything the Devices screen shows.
#[derive(Debug, Serialize)]
pub struct Devices {
    pub subtitle: String,
    pub scanned_text: Option<String>,
    pub scanning: bool,
    pub blocked: bool,
    pub rows: Vec<Row>,
}

/// How long ago something happened, in words.
fn ago(seconds: f64) -> String {
    let count = |amount: f64, unit: &str| {
        let amount = amount as i64;
        format!("{amount} {unit}{} ago", if amount == 1 { "" } else { "s" })
    };
    match seconds {
        seconds if seconds < 60.0 => "just now".to_string(),
        seconds if seconds < 3600.0 => count(seconds / 60.0, "minute"),
        seconds if seconds < 86_400.0 => count(seconds / 3600.0, "hour"),
        seconds if seconds < 172_800.0 => "yesterday".to_string(),
        seconds => count(seconds / 86_400.0, "day"),
    }
}

/// The SF Symbol for a device: the router's for the router, otherwise a guess from the name.
fn symbol(name: &str, is_router: bool) -> &'static str {
    let name = name.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| name.contains(word));
    if is_router {
        "wifi.router"
    } else if has(&["tv"]) {
        "tv"
    } else if has(&["iphone", "phone", "android"]) {
        "iphone"
    } else if has(&["ipad", "tab"]) {
        "ipad"
    } else if has(&["mac", "laptop", "pc"]) {
        "laptopcomputer"
    } else {
        "questionmark.circle"
    }
}

fn is_online(device: &SeenDevice, network: &Network, now: f64) -> bool {
    match network.last_scan {
        Some(last_scan) => device.last_seen >= last_scan - SCAN_SLACK_SECS,
        None => now - device.last_seen < RECENT_SECS,
    }
}

/// Reads the device list as of `now`, most recently seen first; dates follow its time zone.
pub fn load<Tz: TimeZone>(
    store: &Store,
    network: &Network,
    now: &DateTime<Tz>,
) -> Result<Devices, String>
where
    Tz::Offset: std::fmt::Display,
{
    let seconds = now.timestamp() as f64;
    let rows: Vec<Row> = store
        .devices()
        .map_err(text)?
        .into_iter()
        .map(|device| {
            let online = is_online(&device, network, seconds);
            let badge = if network.gateway.as_deref() == Some(&device.ip) {
                Some("Router")
            } else if network.own_ip.as_deref() == Some(&device.ip) {
                Some("This Mac")
            } else {
                None
            };
            let first_seen = now
                .timezone()
                .timestamp_opt(device.first_seen as i64, 0)
                .single()
                .map_or_else(String::new, |date| date.format("%-d %b %Y").to_string());
            Row {
                symbol: symbol(device.display_name(), badge == Some("Router")),
                name: device.display_name().to_string(),
                label: device.label.clone().unwrap_or_default(),
                badge,
                online,
                first_seen_text: first_seen,
                last_seen_text: if online {
                    "Now".to_string()
                } else {
                    ago(seconds - device.last_seen)
                },
                mac: device.mac,
                ip: device.ip,
            }
        })
        .collect();
    Ok(Devices {
        subtitle: format!(
            "{} online now, {} seen on this network",
            rows.iter().filter(|row| row.online).count(),
            rows.len()
        ),
        scanned_text: network
            .last_scan
            .map(|last_scan| format!("Scanned {}", ago(seconds - last_scan))),
        scanning: network.scanning,
        blocked: network.blocked,
        rows,
    })
}

/// Sets the user's name for a device; a blank name clears it.
pub fn rename(store: &Store, mac: &str, label: &str) -> Result<(), String> {
    if label.len() > MAX_LABEL_BYTES {
        return Err("That name is too long.".to_string());
    }
    store
        .set_device_label(mac, label)
        .map_err(|error| format!("Could not rename the device: {error}"))
}

/// What one scan found.
#[cfg(target_os = "macos")]
pub struct Scan {
    pub found: Vec<bandwise_core::Device>,
    pub gateway: Option<String>,
    pub own_ip: Option<String>,
}

/// Prompts every host on the subnet into the ARP table, waits for the answers and reads the table.
/// Names come from a reverse lookup of the answering hosts only.
#[cfg(target_os = "macos")]
pub fn scan() -> Scan {
    use crate::system;

    let route = system::default_route();
    let address = route
        .as_ref()
        .and_then(|route| system::ipv4_address(&route.interface));
    if let Some((ip, mask)) = address {
        system::sweep(&bandwise_core::subnet_hosts(
            &ip.to_string(),
            &mask.to_string(),
        ));
        std::thread::sleep(std::time::Duration::from_secs(2));
    }
    let found = system::arp_table()
        .into_iter()
        .map(|device| bandwise_core::Device {
            name: system::host_name(&device.ip).unwrap_or(device.name),
            ..device
        })
        .collect();
    Scan {
        found,
        gateway: route.map(|route| route.gateway),
        own_ip: address.map(|(ip, _)| ip.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bandwise_core::Device;
    use chrono::FixedOffset;

    fn device(name: &str, ip: &str, mac: &str) -> Device {
        Device {
            name: name.to_string(),
            ip: ip.to_string(),
            mac: mac.to_string(),
        }
    }

    #[test]
    fn lists_devices_with_online_state_badges_and_names() {
        let path = std::env::temp_dir().join(format!(
            "bandwise-app-{}-devices.sqlite",
            std::process::id()
        ));
        let remove = || {
            for suffix in ["", "-wal", "-shm"] {
                let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
            }
        };
        remove();
        let store = Store::open(&path).expect("store");
        let now = FixedOffset::east_opt(19_800)
            .and_then(|zone| zone.with_ymd_and_hms(2026, 12, 4, 12, 0, 0).single())
            .expect("date");
        let seconds = now.timestamp() as f64;
        let router = device("router.lan", "192.168.1.1", "aa:bb:cc:00:00:01");
        let phone = device("Unknown", "192.168.1.7", "aa:bb:cc:00:00:02");
        let old = device("tv.lan", "192.168.1.9", "aa:bb:cc:00:00:03");
        store
            .record_devices(std::slice::from_ref(&old), seconds - 3.0 * 86_400.0)
            .expect("old");
        store
            .record_devices(&[router, phone], seconds - 120.0)
            .expect("recent");
        rename(&store, "aa:bb:cc:00:00:02", "  Asha's phone ").expect("rename");
        assert!(rename(&store, "aa:bb:cc:00:00:02", &"x".repeat(256)).is_err());

        let before_scan = load(&store, &Network::default(), &now).expect("devices");
        assert_eq!(before_scan.subtitle, "2 online now, 3 seen on this network");
        assert_eq!(before_scan.scanned_text, None);

        let network = Network {
            last_scan: Some(seconds - 100.0),
            gateway: Some("192.168.1.1".to_string()),
            own_ip: Some("192.168.1.4".to_string()),
            ..Network::default()
        };
        let devices = load(&store, &network, &now).expect("devices");
        assert_eq!(
            devices.scanned_text.as_deref(),
            Some("Scanned 1 minute ago")
        );
        let by_mac = |mac: &str| {
            devices
                .rows
                .iter()
                .find(|row| row.mac.ends_with(mac))
                .expect("row")
        };
        assert_eq!(by_mac("01").badge, Some("Router"));
        assert_eq!(by_mac("01").last_seen_text, "Now");
        assert_eq!(by_mac("02").name, "Asha's phone");
        assert_eq!(by_mac("02").label, "Asha's phone");
        assert_eq!(by_mac("02").badge, None);
        assert!(!by_mac("03").online);
        assert_eq!(by_mac("03").last_seen_text, "3 days ago");
        let symbols = ["01", "02", "03"].map(|mac| by_mac(mac).symbol);
        assert_eq!(symbols, ["wifi.router", "iphone", "tv"]);
        assert_eq!(symbol("Galaxy Tab", false), "ipad");
        assert_eq!(symbol("Asha's MacBook", false), "laptopcomputer");
        assert_eq!(symbol("Unknown device", false), "questionmark.circle");
        assert_eq!(by_mac("03").first_seen_text, "1 Dec 2026");

        rename(&store, "aa:bb:cc:00:00:02", " ").expect("clear");
        let cleared = load(&store, &network, &now).expect("devices");
        let phone = cleared.rows.iter().find(|row| row.mac.ends_with("02"));
        assert_eq!(phone.map(|row| row.name.as_str()), Some("Unknown device"));
        drop(store);
        remove();
    }

    /// Sweeps the real network; needs Local Network access for the program that runs the tests:
    /// `cargo test -p bandwise -- --ignored real_scan`.
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "sends packets to the local network"]
    fn real_scan_finds_the_router() {
        let scan = scan();
        let gateway = scan.gateway.expect("a default route");
        assert!(scan.own_ip.is_some());
        assert!(
            scan.found.iter().any(|device| device.ip == gateway),
            "{} devices found, the router is not one of them",
            scan.found.len()
        );
    }

    #[test]
    fn elapsed_time_reads_naturally() {
        let texts: Vec<String> = [5.0, 60.0, 150.0, 3600.0, 7300.0, 90_000.0, 260_000.0]
            .into_iter()
            .map(ago)
            .collect();
        assert_eq!(
            texts,
            [
                "just now",
                "1 minute ago",
                "2 minutes ago",
                "1 hour ago",
                "2 hours ago",
                "yesterday",
                "3 days ago"
            ]
        );
    }
}
