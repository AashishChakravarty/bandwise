//! Pure logic for the usage tracker: parsing system tool output, alert rules, formatting, time keys,
//! axis ticks and the throttle commands. No UI and no I/O.

use std::collections::HashMap;
use std::hash::Hash;

use chrono::{DateTime, Datelike, NaiveDate, TimeZone, Timelike};

/// Size of macOS's `struct rt_msghdr`, the header of each routing message in the kernel's ARP dump.
pub const RT_MSGHDR_SIZE: usize = 92;
/// macOS's `AF_INET` socket address family.
pub const AF_INET: u8 = 2;
/// macOS's `AF_LINK` socket address family.
pub const AF_LINK: u8 = 18;

/// Bytes one process received and sent, as nettop reports them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcSample {
    pub name: String,
    pub pid: i32,
    pub rx: i64,
    pub tx: i64,
}

/// Parses `nettop -P -x -J bytes_in,bytes_out` CSV rows of the form `name.pid,rx,tx,`.
pub fn parse_nettop(out: &str) -> Vec<ProcSample> {
    out.split('\n')
        .filter_map(|line| {
            let mut fields = line.split(',');
            let (process, rx, tx) = (fields.next()?, fields.next()?, fields.next()?);
            let (name, pid) = process.rsplit_once('.')?;
            Some(ProcSample {
                name: name.to_string(),
                pid: pid.parse().ok()?,
                rx: rx.parse().ok()?,
                tx: tx.parse().ok()?,
            })
        })
        .collect()
}

/// Reads `nettop -d -L 0` output as it streams in and returns each completed block of per-process
/// deltas. The first block is dropped because it holds lifetime totals, not a delta.
#[derive(Debug, Default)]
pub struct NettopStream {
    buffer: Vec<u8>,
    block: Vec<ProcSample>,
    headers_seen: u8,
}

impl NettopStream {
    /// An empty stream that has seen no output yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a chunk of output and returns the blocks it completed, without idle processes.
    pub fn feed(&mut self, data: &[u8]) -> Vec<Vec<ProcSample>> {
        self.buffer.extend_from_slice(data);
        let mut completed = Vec::new();
        while let Some(newline) = self.buffer.iter().position(|&byte| byte == b'\n') {
            let bytes: Vec<u8> = self.buffer.drain(..=newline).collect();
            let line = String::from_utf8_lossy(&bytes[..newline]);
            if line.starts_with(',') {
                let block = std::mem::take(&mut self.block);
                if self.headers_seen >= 2 {
                    completed.push(
                        block
                            .into_iter()
                            .filter(|s| s.rx.saturating_add(s.tx) > 0)
                            .collect(),
                    );
                } else {
                    self.headers_seen += 1;
                }
            } else {
                self.block.extend(parse_nettop(&line));
            }
        }
        completed
    }
}

/// Names a process after its outermost `.app` bundle so helpers count towards their parent app.
pub fn app_name(path: Option<&str>, fallback: &str) -> String {
    const GENERIC: [&str; 8] = [
        "bin", "sbin", "libexec", "lib", "versions", "Versions", "Current", "MacOS",
    ];
    let Some(path) = path else {
        return fallback.to_string();
    };
    let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    if let Some(bundle) = parts.iter().find_map(|part| part.strip_suffix(".app")) {
        return bundle.to_string();
    }
    // Tools installed as `<name>/versions/1.2.3` get named after the tool, not the version number.
    parts
        .iter()
        .rev()
        .find(|part| part.chars().any(char::is_alphabetic) && !GENERIC.contains(part))
        .map_or_else(|| fallback.to_string(), |part| part.to_string())
}

/// Names the outermost `.app` bundle containing the executable, used to show the app's icon.
pub fn app_bundle_path(path: Option<&str>) -> Option<String> {
    let path = path?;
    let end = path.find(".app/")?;
    Some(format!("{}.app", &path[..end]))
}

/// A host found on the local network.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub name: String,
    pub ip: String,
    pub mac: String,
}

/// Parses the kernel's ARP table (`sysctl` with `NET_RT_FLAGS` and `RTF_LLINFO`): one routing message per
/// entry, each a header followed by the IPv4 address and the link-layer address. Keeps real hosts only
/// (no unresolved, broadcast or multicast entries) and stops at the first malformed message.
pub fn parse_arp_table(dump: &[u8]) -> Vec<Device> {
    let mut devices = Vec::new();
    let mut offset = 0;
    while offset + 2 <= dump.len() {
        let length = usize::from(dump[offset]) | usize::from(dump[offset + 1]) << 8;
        if length == 0 || offset + length > dump.len() {
            break;
        }
        let address = offset + RT_MSGHDR_SIZE;
        offset += length;
        if address + 8 > offset || dump[address + 1] != AF_INET {
            continue;
        }
        // Each address is padded to a 4-byte boundary, as the kernel's ROUNDUP does.
        let link = address + usize::from(dump[address]).max(1).div_ceil(4) * 4;
        if link + 8 > offset || dump[link + 1] != AF_LINK {
            continue;
        }
        let mac_start = link + 8 + usize::from(dump[link + 5]);
        if dump[link + 6] != 6 || mac_start + 6 > offset {
            continue;
        }
        let mac = join(
            dump[mac_start..mac_start + 6]
                .iter()
                .map(|byte| format!("{byte:02x}")),
            ":",
        );
        if mac == "ff:ff:ff:ff:ff:ff" || dump[address + 4] >= 224 {
            continue;
        }
        let ip = join(
            dump[address + 4..address + 8].iter().map(u8::to_string),
            ".",
        );
        devices.push(Device {
            name: "Unknown".to_string(),
            ip,
            mac,
        });
    }
    devices
}

fn join(parts: impl Iterator<Item = String>, separator: &str) -> String {
    parts.collect::<Vec<_>>().join(separator)
}

/// True when usage has reached the limit and no alert was sent yet for this period (a day or month key).
pub fn alert_due(used: i64, limit_gb: f64, last_alerted: &str, period: &str) -> bool {
    limit_gb > 0.0 && used as f64 >= limit_gb * (1u64 << 30) as f64 && last_alerted != period
}

/// A byte count in binary units, such as `1.5 KB` or `250 MB`.
pub fn format_bytes(n: i64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = n as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{n} B")
    } else {
        format_scaled(value, UNITS[unit])
    }
}

/// Whether a usage limit of `gb` gigabytes reads best in megabytes: one under a gigabyte, or one
/// that needs more than a decimal in gigabytes.
pub fn limit_in_megabytes(gb: f64) -> bool {
    let tenths = gb * 10.0;
    gb < 1.0 || (tenths - tenths.round()).abs() >= 1e-6
}

/// A usage limit of `gb` gigabytes in the unit it reads best in, such as `200 GB`, `2.5 GB` or
/// `500 MB`.
pub fn format_limit(gb: f64) -> String {
    let (value, unit) = if limit_in_megabytes(gb) {
        (gb * 1024.0, "MB")
    } else {
        (gb, "GB")
    };
    let value = (value * 10.0).round() / 10.0;
    if value == value.round() {
        format!("{value:.0} {unit}")
    } else {
        format!("{value:.1} {unit}")
    }
}

fn format_scaled(value: f64, unit: &str) -> String {
    if value < 100.0 {
        format!("{value:.1} {unit}")
    } else {
        format!("{value:.0} {unit}")
    }
}

/// A transfer rate, as bytes (`2.4 MB/s`) or as bits the way ISPs advertise speed (`19.2 Mbps`).
pub fn format_rate(bytes_per_second: i64, bits: bool) -> String {
    if bits {
        format_bits(bytes_per_second as f64 * 8.0)
    } else {
        format_bytes(bytes_per_second) + "/s"
    }
}

/// Bits per second in decimal units, as speed tests and broadband plans quote them.
pub fn format_bits(bits_per_second: f64) -> String {
    const UNITS: [&str; 4] = ["bps", "Kbps", "Mbps", "Gbps"];
    let mut value = bits_per_second;
    let mut unit = 0;
    while value >= 1000.0 && unit < UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{value:.0} bps")
    } else {
        format_scaled(value, UNITS[unit])
    }
}

/// One labelled position on a chart axis.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Tick {
    pub value: f64,
    pub label: String,
}

/// Ticks from zero that cover `max_value` (bytes, or bytes per second) on round numbers of a single unit,
/// so a chart reads "0, 0.5 GB, 1 GB" rather than raw byte counts in mixed units. Bytes use the same
/// binary units as `format_bytes`; with `bits` the values are shown in decimal bit rates like `format_bits`.
/// `count` is the number of steps to aim for (the app uses 4).
pub fn axis_ticks(max_value: f64, bits: bool, per_second: bool, count: u32) -> Vec<Tick> {
    const BIT_UNITS: [&str; 4] = ["bps", "Kbps", "Mbps", "Gbps"];
    const BYTE_UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let (base, units, per_byte): (f64, &[&str], f64) = if bits {
        (1000.0, &BIT_UNITS, 8.0)
    } else {
        (1024.0, &BYTE_UNITS, 1.0)
    };
    let suffix = if per_second && !bits { "/s" } else { "" };
    let scaled = (max_value * per_byte).max(1.0);
    let mut unit = 0;
    while unit < units.len() - 1 && base.powi(unit as i32 + 1) <= scaled {
        unit += 1;
    }
    let unit_size = base.powi(unit as i32);
    let in_unit = scaled / unit_size;
    let raw_step = in_unit / f64::from(count.max(1));
    let magnitude = 10f64.powf(raw_step.log10().floor());
    let mut step = [1.0, 2.0, 2.5, 5.0, 10.0]
        .into_iter()
        .map(|factor| factor * magnitude)
        .find(|candidate| *candidate >= raw_step)
        .unwrap_or(10.0 * magnitude);
    if unit == 0 {
        step = step.max(1.0);
    }
    let steps = ((in_unit / step).ceil() as u32).max(1);
    (0..=steps)
        .map(|k| {
            let amount = f64::from(k) * step;
            let label = if k == 0 {
                "0".to_string()
            } else if amount == amount.round() {
                format!("{amount:.0} {}{suffix}", units[unit])
            } else {
                format!("{amount:.1} {}{suffix}", units[unit])
            };
            Tick {
                value: amount * unit_size / per_byte,
                label,
            }
        })
        .collect()
}

/// Whole-Mac bandwidth cap built on macOS's dummynet pipes, confined to its own pf anchor.
pub mod throttle {
    /// Shell commands that remove the cap and restore the system's pf rules.
    pub const OFF_SCRIPT: &str =
        "pfctl -q -a bandwise -F all 2>/dev/null; pfctl -q -f /etc/pf.conf 2>/dev/null; \
        dnctl -q pipe delete 4711; dnctl -q pipe delete 4712; true";

    /// Shell commands that cap the interface's download and upload speed.
    /// Returns `None` for input that is not safe to place in a root shell command.
    pub fn on_script(iface: &str, down_mbps: u32, up_mbps: u32) -> Option<String> {
        let digits_at = iface.find(|c: char| !c.is_ascii_lowercase())?;
        let digits = &iface[digits_at..];
        let safe_iface = digits_at > 0 && digits.bytes().all(|byte| byte.is_ascii_digit());
        if !safe_iface || !(1..=10_000).contains(&down_mbps) || !(1..=10_000).contains(&up_mbps) {
            return None;
        }
        Some(
            [
                format!("dnctl pipe 4711 config bw {down_mbps}Mbit/s"),
                format!("dnctl pipe 4712 config bw {up_mbps}Mbit/s"),
                "(cat /etc/pf.conf; echo 'dummynet-anchor \"bandwise\"') | pfctl -q -f - 2>/dev/null".to_string(),
                format!(
                    "printf 'dummynet in on {iface} all pipe 4711\\ndummynet out on {iface} all pipe 4712\\n' \
                     | pfctl -q -a bandwise -f -"
                ),
                "(pfctl -q -E 2>/dev/null || true)".to_string(),
            ]
            .join(" && "),
        )
    }

    /// Wraps a shell command in AppleScript that runs it as root after asking for a password.
    pub fn apple_script(shell: &str) -> String {
        let escaped = shell.replace('\\', "\\\\").replace('"', "\\\"");
        format!("do shell script \"{escaped}\" with administrator privileges")
    }
}

/// `yyyy-MM-dd` for a calendar date; the store's day key.
pub fn date_key(date: NaiveDate) -> String {
    format!("{:04}-{:02}-{:02}", date.year(), date.month(), date.day())
}

/// `yyyy-MM-dd` in the date's time zone; the store's day key.
pub fn day_key<Tz: TimeZone>(date: &DateTime<Tz>) -> String {
    date_key(date.date_naive())
}

/// `yyyy-MM-dd HH` in the date's time zone; the store's hour key.
pub fn hour_key<Tz: TimeZone>(date: &DateTime<Tz>) -> String {
    format!("{} {:02}", day_key(date), date.hour())
}

/// Bytes received and sent between two readings of per-adapter byte counters, each keyed by its
/// adapter. An adapter in only one of the readings adds nothing, and neither does a counter that went
/// back: one that appears or restarts says nothing about the time between the readings.
pub fn counter_growth<Adapter: Eq + Hash>(
    before: &HashMap<Adapter, (u64, u64)>,
    now: &HashMap<Adapter, (u64, u64)>,
) -> (u64, u64) {
    now.iter()
        .filter_map(|(adapter, counters)| Some((before.get(adapter)?, counters)))
        .fold((0, 0), |(rx, tx), (before, now)| {
            (
                rx + now.0.saturating_sub(before.0),
                tx + now.1.saturating_sub(before.1),
            )
        })
}

/// The name to show for a Windows program: the one Windows gives it, or else its file's name
/// without the folder and `.exe`. Windows identifies a desktop program by its path, and its own
/// activity by no name and no path at all.
pub fn program_name(name: &str, id: &str) -> String {
    let name = name.trim();
    let given = if name.is_empty() { id.trim() } else { name };
    if given.is_empty() {
        return "System".to_string();
    }
    let file = given.rsplit(['\\', '/']).next().unwrap_or(given);
    let stem = file
        .rsplit_once('.')
        .filter(|(_, extension)| extension.eq_ignore_ascii_case("exe"))
        .map_or(file, |(stem, _)| stem);
    if stem.is_empty() {
        "Unknown".to_string()
    } else {
        stem.to_string()
    }
}
