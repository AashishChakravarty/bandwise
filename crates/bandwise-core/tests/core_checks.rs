//! Checks for parsing, formatting, alert, throttle, network, speed-test and budget logic.

use std::collections::HashMap;

use bandwise_core::*;
use chrono::{FixedOffset, TimeZone, Timelike, Utc};

fn sample(name: &str, pid: i32, rx: i64, tx: i64) -> ProcSample {
    ProcSample {
        name: name.to_string(),
        pid,
        rx,
        tx,
    }
}

fn device(ip: &str, mac: &str) -> Device {
    Device {
        name: "Unknown".to_string(),
        ip: ip.to_string(),
        mac: mac.to_string(),
    }
}

fn labels(ticks: &[Tick]) -> Vec<&str> {
    ticks.iter().map(|tick| tick.label.as_str()).collect()
}

#[test]
fn parses_nettop_rows_and_skips_header() {
    let out = ",bytes_in,bytes_out,\n\
               apsd.383,7608,97021,\n\
               Google Chrome H.3976,22897941,1131796,\n\
               Code Helper (Pl.97948,0,0,\n\
               com.apple.WebKi.512,10,20,";
    assert_eq!(
        parse_nettop(out),
        [
            sample("apsd", 383, 7608, 97021),
            sample("Google Chrome H", 3976, 22_897_941, 1_131_796),
            sample("Code Helper (Pl", 97948, 0, 0),
            sample("com.apple.WebKi", 512, 10, 20),
        ]
    );
}

#[test]
fn stream_drops_lifetime_block_and_handles_split_chunks() {
    let mut stream = NettopStream::new();
    let header = ",bytes_in,bytes_out,\n";
    assert!(stream
        .feed(format!("{header}a.1,9000,9000,\n{header}a.1,50,").as_bytes())
        .is_empty());
    let blocks = stream.feed(format!("5,\nidle.2,0,0,\n{header}a.1,7,0,\n{header}").as_bytes());
    assert_eq!(blocks, [[sample("a", 1, 50, 5)], [sample("a", 1, 7, 0)]]);

    let mut crlf = NettopStream::new();
    let crlf_header = ",bytes_in,bytes_out,\r\n";
    let crlf_blocks = crlf.feed(
        format!("{crlf_header}a.1,1,1,\r\n{crlf_header}b.2,3,4,\r\n{crlf_header}").as_bytes(),
    );
    assert_eq!(crlf_blocks, [[sample("b", 2, 3, 4)]]);
}

const CHROME_HELPER: &str = "/Applications/Google Chrome.app/Contents/Frameworks/Google Chrome Framework.framework/Helpers/Google Chrome Helper.app/Contents/MacOS/Google Chrome Helper";

#[test]
fn app_name_folds_helpers_into_outermost_bundle() {
    assert_eq!(
        app_name(Some(CHROME_HELPER), "Google Chrome H"),
        "Google Chrome"
    );
    assert_eq!(app_name(Some("/usr/libexec/apsd"), "apsd"), "apsd");
    assert_eq!(app_name(None, "mystery"), "mystery");
    assert_eq!(
        app_name(
            Some("/Users/x/.local/share/claude/versions/2.1.336"),
            "2.1.336"
        ),
        "claude"
    );
    assert_eq!(app_name(Some("/opt/tool/bin/1.0"), "1.0"), "tool");
}

/// One entry as the kernel's ARP dump lays it out: routing header, IPv4 address, link-layer address.
fn arp_message(ip: [u8; 4], mac: &[u8]) -> Vec<u8> {
    let mut address = vec![0u8; 16];
    address[0] = 16;
    address[1] = AF_INET;
    address[4..8].copy_from_slice(&ip);
    let name = b"en0";
    let mut link = vec![0u8; 8];
    link.extend_from_slice(name);
    link.extend_from_slice(mac);
    link[0] = link.len() as u8;
    link[1] = AF_LINK;
    link[5] = name.len() as u8;
    link[6] = mac.len() as u8;
    while !link.len().is_multiple_of(4) {
        link.push(0);
    }
    let length = RT_MSGHDR_SIZE + address.len() + link.len();
    let mut message = vec![0u8; RT_MSGHDR_SIZE];
    message[0] = (length & 255) as u8;
    message[1] = (length >> 8) as u8;
    message.extend(address);
    message.extend(link);
    message
}

#[test]
fn parses_kernel_arp_table_and_drops_broadcast_and_incomplete() {
    let dump = [
        arp_message([192, 168, 1, 1], &[2, 0, 0, 0, 0, 1]),
        arp_message([192, 168, 1, 20], &[2, 0, 0, 0, 0, 0x2B]),
        arp_message([192, 168, 1, 77], &[]),
        arp_message([192, 168, 1, 255], &[255, 255, 255, 255, 255, 255]),
        arp_message([224, 0, 0, 251], &[1, 0, 0x5E, 0, 0, 0xFB]),
    ]
    .concat();
    assert_eq!(
        parse_arp_table(&dump),
        [
            device("192.168.1.1", "02:00:00:00:00:01"),
            device("192.168.1.20", "02:00:00:00:00:2b")
        ]
    );
    assert!(parse_arp_table(&[]).is_empty());
    assert!(parse_arp_table(&[200, 0, 1]).is_empty());
    assert_eq!(parse_arp_table(&dump[..dump.len() - 3]).len(), 2);
}

#[test]
fn alert_fires_once_per_period_and_only_with_a_limit() {
    let gb: i64 = 1 << 30;
    assert!(alert_due(5 * gb, 5.0, "", "2026-12-04"));
    assert!(!alert_due(5 * gb, 5.0, "2026-12-04", "2026-12-04"));
    assert!(!alert_due(4 * gb, 5.0, "", "2026-12-04"));
    assert!(!alert_due(99 * gb, 0.0, "", "2026-12-04"));
}

#[test]
fn throttle_script_rejects_unsafe_input() {
    assert_eq!(throttle::on_script("en0; rm -rf /", 10, 5), None);
    assert_eq!(throttle::on_script("en0", 0, 5), None);
    let script = throttle::on_script("en0", 10, 5).expect("valid input");
    assert!(script.contains("bw 10Mbit/s"));
    assert!(script.contains("on en0"));
}

#[test]
fn apple_script_escapes_quotes_and_backslashes() {
    assert_eq!(
        throttle::apple_script(r#"echo "a\n""#),
        r#"do shell script "echo \"a\\n\"" with administrator privileges"#
    );
}

#[test]
fn formats_bytes() {
    assert_eq!(format_bytes(0), "0 B");
    assert_eq!(format_bytes(1536), "1.5 KB");
    assert_eq!(format_bytes(250 * 1024 * 1024), "250 MB");
    assert_eq!(format_bytes(3 * (1 << 30) + (1 << 29)), "3.5 GB");
}

#[test]
fn formats_limits_in_the_unit_that_reads_best() {
    assert_eq!(format_limit(200.0), "200 GB");
    assert_eq!(format_limit(2.5), "2.5 GB");
    assert_eq!(format_limit(500.0 / 1024.0), "500 MB");
    assert_eq!(format_limit(1500.0 / 1024.0), "1500 MB");
    assert_eq!(format_limit(2048.0 / 1024.0), "2 GB");
    assert_eq!(format_limit(0.5 / 1024.0), "0.5 MB");
    assert_eq!(format_limit(0.5), "512 MB");
    assert!(!limit_in_megabytes(40.0));
    assert!(!limit_in_megabytes(2.5));
    assert!(limit_in_megabytes(0.5));
    assert!(limit_in_megabytes(1500.0 / 1024.0));
}

#[test]
fn keys_use_the_dates_local_time() {
    let kolkata = FixedOffset::east_opt(5 * 3600 + 1800).expect("valid offset");
    let date = kolkata
        .with_ymd_and_hms(2026, 12, 4, 21, 15, 0)
        .single()
        .expect("valid date");
    assert_eq!(day_key(&date), "2026-12-04");
    assert_eq!(hour_key(&date), "2026-12-04 21");
    assert_eq!(hour_key(&date.with_timezone(&Utc)), "2026-12-04 15");
}

#[test]
fn formats_rates_in_bytes_and_bits() {
    assert_eq!(format_rate(0, false), "0 B/s");
    assert_eq!(format_rate(1536, false), "1.5 KB/s");
    assert_eq!(format_rate(100, true), "800 bps");
    assert_eq!(format_rate(1_500, true), "12.0 Kbps");
    assert_eq!(format_rate(31_250_000, true), "250 Mbps");
    assert_eq!(format_bits(27_342_444.0), "27.3 Mbps");
    assert_eq!(format_bits(1_200_000_000.0), "1.2 Gbps");
}

#[test]
fn bundle_path_is_the_outermost_app() {
    assert_eq!(
        app_bundle_path(Some(CHROME_HELPER)).as_deref(),
        Some("/Applications/Google Chrome.app")
    );
    assert_eq!(app_bundle_path(Some("/usr/libexec/apsd")), None);
    assert_eq!(app_bundle_path(None), None);
}

#[test]
fn subnet_hosts_only_for_small_private_networks() {
    let home = subnet_hosts("192.168.1.188", "255.255.255.0");
    assert_eq!(home.len(), 253);
    assert_eq!(home.first().map(String::as_str), Some("192.168.1.1"));
    assert_eq!(home.last().map(String::as_str), Some("192.168.1.254"));
    assert!(!home.contains(&"192.168.1.188".to_string()));
    assert_eq!(subnet_hosts("192.168.1.10", "255.255.252.0").len(), 1021);
    assert_eq!(subnet_hosts("172.20.3.4", "255.255.255.0").len(), 253);
    assert!(subnet_hosts("10.0.0.5", "255.255.0.0").is_empty());
    assert!(subnet_hosts("8.8.8.8", "255.255.255.0").is_empty());
    assert!(subnet_hosts("garbage", "255.255.255.0").is_empty());
}

#[test]
fn parses_network_quality_json() {
    let date = 1_796_000_000.0;
    let json = r#"{"dl_throughput": 27342444, "ul_throughput": 22085920, "base_rtt": 67.6, "responsiveness": 55.05, "interface_name": "en0"}"#;
    assert_eq!(
        parse_speed_test(json.as_bytes(), date),
        Some(SpeedTest {
            date,
            down_bps: 27_342_444.0,
            up_bps: 22_085_920.0,
            latency_ms: 67.6,
            rpm: 55.05
        })
    );
    assert_eq!(parse_speed_test(br#"{"ul_throughput": 1}"#, date), None);
    assert_eq!(parse_speed_test(b"not json", date), None);
}

#[test]
fn axis_ticks_land_on_round_numbers_of_one_unit() {
    let gb = (1u64 << 30) as f64;
    let mb = (1u64 << 20) as f64;
    let gigabytes = axis_ticks(1.9 * gb, false, false, 4);
    assert_eq!(
        labels(&gigabytes),
        ["0", "0.5 GB", "1 GB", "1.5 GB", "2 GB"]
    );
    assert_eq!(gigabytes.last().map(|tick| tick.value), Some(2.0 * gb));
    assert_eq!(
        labels(&axis_ticks(95.4 * mb, false, false, 4)),
        ["0", "25 MB", "50 MB", "75 MB", "100 MB"]
    );
    assert_eq!(
        labels(&axis_ticks(286.0 * mb, false, false, 4)),
        ["0", "100 MB", "200 MB", "300 MB"]
    );
    assert_eq!(
        labels(&axis_ticks(3.0 * mb, false, true, 4)),
        ["0", "1 MB/s", "2 MB/s", "3 MB/s"]
    );
    let megabits = axis_ticks(4_000_000.0, true, false, 4);
    assert_eq!(
        labels(&megabits),
        ["0", "10 Mbps", "20 Mbps", "30 Mbps", "40 Mbps"]
    );
    assert_eq!(megabits.last().map(|tick| tick.value), Some(5_000_000.0));
    assert_eq!(labels(&axis_ticks(0.0, false, false, 4)), ["0", "1 B"]);
}

#[test]
fn budgets_alert_once_per_period() {
    let gb: i64 = 1 << 30;
    let alerted = |budget: AppBudget, key: &str| AppBudget {
        alerted_for: key.to_string(),
        ..budget
    };
    let budgets = [
        AppBudget::new("Dropbox", Period::Day, 2 * gb),
        alerted(AppBudget::new("Steam", Period::Month, 50 * gb), "2026-12"),
        alerted(AppBudget::new("Zoom", Period::Day, gb), "2026-12-03"),
        AppBudget::new("Slack", Period::Day, gb),
    ];
    let usage = |rows: &[(&str, i64)]| {
        rows.iter()
            .map(|(app, bytes)| (app.to_string(), *bytes))
            .collect::<HashMap<_, _>>()
    };
    let passed = budgets_passed(
        &budgets,
        &usage(&[("Dropbox", 3 * gb), ("Zoom", gb), ("Slack", gb - 1)]),
        &usage(&[("Steam", 60 * gb)]),
        "2026-12-04",
    );
    assert_eq!(
        passed
            .iter()
            .map(|p| p.budget.app.as_str())
            .collect::<Vec<_>>(),
        ["Dropbox", "Zoom"]
    );
    assert_eq!(
        passed.iter().map(|p| p.used).collect::<Vec<_>>(),
        [3 * gb, gb]
    );
    assert_eq!(
        passed
            .iter()
            .map(|p| p.period_key.as_str())
            .collect::<Vec<_>>(),
        ["2026-12-04", "2026-12-04"]
    );
}

fn record(app: &str, start: i64, end: i64, rx: i64, tx: i64) -> UsageRecord {
    UsageRecord {
        app: app.to_string(),
        start,
        end,
        rx,
        tx,
    }
}

fn hour_row(hour: &str, app: &str, rx: i64, tx: i64) -> HourUsage {
    HourUsage {
        hour: hour.to_string(),
        app: app.to_string(),
        rx,
        tx,
    }
}

#[test]
fn spreads_records_over_local_hours_without_losing_bytes() {
    let kolkata = FixedOffset::east_opt(5 * 3600 + 1800).expect("valid offset");
    let at = |hour, minute| {
        kolkata
            .with_ymd_and_hms(2026, 12, 4, hour, minute, 0)
            .single()
            .expect("valid time")
    };
    // A closed two-hour bucket from 15:30 to 17:30 covers half of 15:00, all of 16:00 and half of 17:00.
    let closed = record(
        " Chrome ",
        at(15, 30).timestamp(),
        at(17, 30).timestamp(),
        1001,
        4,
    );
    // A bucket still open at 18:10 is spread over its first 40 minutes only.
    let open = record(
        "Maps",
        at(17, 30).timestamp(),
        at(19, 30).timestamp(),
        400,
        0,
    );
    let (rows, refused) = hourly_usage(&[closed.clone(), open, closed], &at(18, 10));
    assert_eq!(refused, 0);
    assert_eq!(
        rows,
        [
            hour_row("2026-12-04 15", "Chrome", 500, 2),
            hour_row("2026-12-04 16", "Chrome", 1000, 4),
            hour_row("2026-12-04 17", "Chrome", 502, 2),
            hour_row("2026-12-04 17", "Maps", 300, 0),
            hour_row("2026-12-04 18", "Maps", 100, 0),
        ]
    );
}

#[test]
fn refuses_records_that_cannot_be_right() {
    let now = Utc
        .with_ymd_and_hms(2026, 12, 4, 12, 0, 0)
        .single()
        .expect("valid time");
    let start = now.timestamp() - 3600;
    let bad = [
        record("  ", start, start + 60, 1, 1),
        record(&"x".repeat(256), start, start + 60, 1, 1),
        record("Negative", start, start + 60, -1, 1),
        record("Absurd", start, start + 60, 1, MAX_RECORD_BYTES + 1),
        record("Backwards", start, start - 60, 1, 1),
        record("Empty", start, start, 1, 1),
        record("Long", start - 90_000, start, 1, 1),
        record("Future", now.timestamp() + 60, now.timestamp() + 120, 1, 1),
        record("Epoch", 0, 60, 1, 1),
        record("Overflow", i64::MIN, i64::MAX, 1, 1),
    ];
    let (rows, refused) = hourly_usage(&bad, &now);
    assert_eq!((rows.len(), refused), (0, bad.len()));

    let (rows, refused) = hourly_usage(&[record("Idle", start, start + 60, 0, 0)], &now);
    assert_eq!((rows.len(), refused), (0, 0));
}

#[test]
fn sync_starts_a_few_hours_before_the_latest_stored_hour() {
    let kolkata = FixedOffset::east_opt(5 * 3600 + 1800).expect("valid offset");
    let now = kolkata
        .with_ymd_and_hms(2026, 12, 4, 18, 10, 25)
        .single()
        .expect("valid time");
    let start = |latest| hour_key(&sync_start(latest, &now));
    assert_eq!(start(Some("2026-12-04 17")), "2026-12-04 11");
    assert_eq!(start(Some("2026-12-04 02")), "2026-12-03 20");
    assert_eq!(start(Some("2026-01-01 00")), "2026-11-04 18");
    assert_eq!(start(Some("2027-01-01 00")), "2026-12-04 18");
    assert_eq!(start(Some("nonsense")), "2026-11-04 18");
    assert_eq!(start(None), "2026-11-04 18");
    let exact = sync_start(None, &now);
    assert_eq!((exact.minute(), exact.second()), (0, 0));
}

#[test]
fn counters_that_appear_vanish_or_restart_add_nothing() {
    let reading = |adapters: &[(u32, u64, u64)]| -> HashMap<u32, (u64, u64)> {
        adapters
            .iter()
            .map(|&(adapter, rx, tx)| (adapter, (rx, tx)))
            .collect()
    };
    let before = reading(&[(1, 1_000, 100), (2, 50_000, 5_000), (3, 9_000, 900)]);
    // Adapter 1 grew, 2 was unplugged, 3 restarted from zero and 4 is new with a lifetime of bytes.
    let now = reading(&[(1, 1_600, 150), (3, 20, 900), (4, 80_000_000, 7_000_000)]);
    assert_eq!(counter_growth(&before, &now), (600, 50));
    assert_eq!(counter_growth(&before, &before), (0, 0));
    assert_eq!(counter_growth(&HashMap::<u32, _>::new(), &now), (0, 0));
}

#[test]
fn running_totals_are_read_a_day_apart_then_an_hour_apart() {
    const HOUR: i64 = 3_600;
    let now = 1_800_000_000 + 1_234;
    // Five and a half days back: daily steps until two days are left, then hourly ones, ending now.
    let times = reading_times(now - 132 * HOUR, now);
    let steps: Vec<i64> = times.windows(2).map(|pair| pair[1] - pair[0]).collect();
    assert_eq!(times.first(), Some(&(now - 132 * HOUR)));
    assert_eq!(times.last(), Some(&now));
    assert_eq!(steps[..4], [24 * HOUR; 4]);
    assert_eq!(steps[4..], [HOUR; 36]);

    assert_eq!(
        reading_times(now - 90 * 60, now),
        [now - 5_400, now - 1_800, now]
    );
    assert_eq!(reading_times(now, now), [now]);
    assert_eq!(reading_times(now + 5, now), [now + 5]);
}

#[test]
fn growth_in_running_totals_becomes_records() {
    let totals = |apps: &[(&str, i64, i64)]| -> HashMap<String, (i64, i64)> {
        apps.iter()
            .map(|&(app, rx, tx)| (app.to_string(), (rx, tx)))
            .collect()
    };
    let times = [1_000, 4_600, 8_200, 9_000];
    // Chrome grows and is then missing from a reading; Mail appears in the second span.
    let readings = [
        totals(&[("Chrome", 100, 10)]),
        totals(&[("Chrome", 250, 10), ("Mail", 5, 7)]),
        totals(&[("Mail", 5, 9)]),
    ];
    let mut records = records_between(&times, &readings);
    records.sort_by(|a, b| (a.start, &a.app).cmp(&(b.start, &b.app)));
    let record = |app: &str, start, end, rx, tx| UsageRecord {
        app: app.to_string(),
        start,
        end,
        rx,
        tx,
    };
    assert_eq!(
        records,
        [
            record("Chrome", 1_000, 4_600, 100, 10),
            record("Chrome", 4_600, 8_200, 150, 0),
            record("Mail", 4_600, 8_200, 5, 7),
            record("Mail", 8_200, 9_000, 0, 2),
        ]
    );
    assert_eq!(records_between(&times[..1], &[]), []);
}

#[test]
fn a_windows_program_is_named_by_windows_or_by_its_file() {
    assert_eq!(
        program_name(" Google Chrome ", r"\device\harddiskvolume3\chrome.exe"),
        "Google Chrome"
    );
    assert_eq!(
        program_name(
            "",
            r"\device\harddiskvolume3\program files\mozilla firefox\firefox.exe"
        ),
        "firefox"
    );
    assert_eq!(program_name(r"C:\Tools\sync.tool.EXE", ""), "sync.tool");
    assert_eq!(
        program_name("", "Microsoft.WindowsStore_8wekyb3d8bbwe"),
        "Microsoft.WindowsStore_8wekyb3d8bbwe"
    );
    assert_eq!(program_name("System", "System"), "System");
    // Windows leaves both blank for its own activity.
    assert_eq!(program_name("  ", ""), "System");
    assert_eq!(program_name("", r"C:\folder\"), "Unknown");
}
