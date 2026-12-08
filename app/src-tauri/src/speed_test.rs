//! The Speed Test screen's data (latest result, 30-day averages, history chart, result list) and the
//! runner for macOS's `networkQuality`, which allows one test at a time.

use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use bandwise_core::{SpeedTest, Store, axis_ticks, format_bits, parse_speed_test};
use chrono::{DateTime, TimeZone};
use serde::Serialize;

use crate::charts::{Chart, Mark, Point, text};
use crate::lock;

const AVERAGE_DAYS: f64 = 30.0;
const RESULTS_SHOWN: usize = 20;
const TICK_COUNT: u32 = 4;
const X_MARKS: usize = 6;

/// The program and arguments of a speed test: about 20 seconds and 80 MB.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub const NETWORK_QUALITY: (&str, &[&str]) = ("/usr/bin/networkQuality", &["-c", "-M", "20"]);

/// One figure of the latest test with the line under it.
#[derive(Debug, Serialize)]
pub struct Tile {
    pub value: String,
    pub caption: String,
}

/// One past test in the result list.
#[derive(Debug, Serialize)]
pub struct ResultRow {
    pub date_text: String,
    pub down_text: String,
    pub up_text: String,
    pub latency_text: String,
}

/// Everything the Speed Test screen shows.
#[derive(Debug, Serialize)]
pub struct SpeedTests {
    pub running: bool,
    pub download: Tile,
    pub upload: Tile,
    pub latency_text: String,
    pub responsiveness_text: String,
    /// Download and upload speed of every test, oldest first; `None` with fewer than two tests.
    pub chart: Option<Chart>,
    /// What to do to get a chart, when there is none.
    pub chart_hint: Option<&'static str>,
    /// The latest tests, newest first.
    pub results: Vec<ResultRow>,
}

fn latency(test: &SpeedTest) -> String {
    format!("{} ms", test.latency_ms.round() as i64)
}

fn date_text<Tz: TimeZone>(zone: &Tz, date: f64, format: &str) -> String
where
    Tz::Offset: std::fmt::Display,
{
    zone.timestamp_opt(date as i64, 0)
        .single()
        .map_or_else(String::new, |date| date.format(format).to_string())
}

/// Every test's speeds, oldest first and evenly spaced. Values are bytes per second, like the other
/// rate charts; the texts are bit rates.
fn chart<Tz: TimeZone>(zone: &Tz, newest_first: &[SpeedTest]) -> Chart
where
    Tz::Offset: std::fmt::Display,
{
    let stride = newest_first.len().div_ceil(X_MARKS).max(1);
    let mut x_marks = Vec::new();
    let points: Vec<Point> = newest_first
        .iter()
        .rev()
        .enumerate()
        .map(|(slot, test)| {
            if slot % stride == 0 {
                x_marks.push(Mark {
                    slot,
                    label: date_text(zone, test.date, "%-d %b"),
                });
            }
            Point {
                slot,
                label: format!(
                    "{}, latency {}",
                    date_text(zone, test.date, "%-d %b %Y, %-I:%M\u{202F}%p"),
                    latency(test)
                ),
                down: (test.down_bps / 8.0) as i64,
                up: (test.up_bps / 8.0) as i64,
                down_text: format_bits(test.down_bps),
                up_text: format_bits(test.up_bps),
                total_text: None,
            }
        })
        .collect();
    let highest = points
        .iter()
        .map(|point| point.down.max(point.up))
        .max()
        .unwrap_or(0);
    let summary = newest_first.first().map_or_else(String::new, |latest| {
        format!(
            "{} tests. Latest: download {}, upload {}.",
            points.len(),
            format_bits(latest.down_bps),
            format_bits(latest.up_bps)
        )
    });
    Chart {
        slots: points.len(),
        y_ticks: axis_ticks(highest as f64, true, true, TICK_COUNT),
        points,
        x_marks,
        summary,
    }
}

/// Reads the speed tests as of `now`; `running` says whether a test is under way.
pub fn load<Tz: TimeZone>(
    store: &Store,
    now: &DateTime<Tz>,
    running: bool,
) -> Result<SpeedTests, String>
where
    Tz::Offset: std::fmt::Display,
{
    let tests = store.speed_tests().map_err(text)?;
    let latest = tests.first();
    let since = now.timestamp() as f64 - AVERAGE_DAYS * 86_400.0;
    let recent: Vec<&SpeedTest> = tests.iter().filter(|test| test.date > since).collect();
    let tile = |pick: fn(&SpeedTest) -> f64| Tile {
        value: latest.map_or_else(|| "–".to_string(), |test| format_bits(pick(test))),
        caption: if recent.is_empty() {
            "No tests in the last 30 days".to_string()
        } else {
            let sum: f64 = recent.iter().map(|test| pick(test)).sum();
            format!("30-day average {}", format_bits(sum / recent.len() as f64))
        },
    };
    let zone = now.timezone();
    Ok(SpeedTests {
        running,
        download: tile(|test| test.down_bps),
        upload: tile(|test| test.up_bps),
        latency_text: latest.map_or_else(|| "–".to_string(), latency),
        responsiveness_text: latest.map_or_else(
            || "–".to_string(),
            |test| format!("{} RPM", test.rpm.round() as i64),
        ),
        chart: (tests.len() >= 2).then(|| chart(&zone, &tests)),
        chart_hint: match tests.len() {
            0 => Some("Run a test to start the history."),
            1 => Some("Run another test to see a trend."),
            _ => None,
        },
        results: tests
            .iter()
            .take(RESULTS_SHOWN)
            .map(|test| ResultRow {
                date_text: date_text(&zone, test.date, "%-d %b %Y, %-I:%M\u{202F}%p"),
                down_text: format_bits(test.down_bps),
                up_text: format_bits(test.up_bps),
                latency_text: latency(test),
            })
            .collect(),
    })
}

/// Runs speed tests one at a time and can end the one under way.
#[derive(Default)]
pub struct Runner {
    running: AtomicBool,
    child: Mutex<Option<Child>>,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
impl Runner {
    /// Whether a test is under way.
    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::Relaxed)
    }

    /// Runs the test program to its end and reads the result it prints, dated `date` (Unix
    /// seconds). Refuses to start while another test runs.
    pub fn run(&self, program: &str, arguments: &[&str], date: f64) -> Result<SpeedTest, String> {
        if self.running.swap(true, Ordering::SeqCst) {
            return Err("A speed test is already running.".to_string());
        }
        let output = self.output(program, arguments);
        self.running.store(false, Ordering::SeqCst);
        parse_speed_test(&output?, date).ok_or_else(|| {
            "The speed test did not finish. Check the connection and try again.".to_string()
        })
    }

    fn output(&self, program: &str, arguments: &[&str]) -> Result<Vec<u8>, String> {
        let failed = |error: std::io::Error| format!("Could not run the speed test: {error}");
        let mut child = Command::new(program)
            .args(arguments)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(failed)?;
        let stdout = child.stdout.take();
        *lock(&self.child) = Some(child);
        let mut output = Vec::new();
        let read = stdout.map_or(Ok(0), |mut stdout| stdout.read_to_end(&mut output));
        if let Some(mut child) = lock(&self.child).take() {
            let _ = child.wait();
        }
        read.map_err(failed)?;
        Ok(output)
    }

    /// Ends the test under way, if any; its `run` then reports that it did not finish.
    pub fn stop(&self) {
        if let Some(child) = lock(&self.child).as_mut() {
            let _ = child.kill();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;
    #[cfg(unix)]
    use std::sync::Arc;
    #[cfg(unix)]
    use std::time::{Duration, Instant};

    #[test]
    fn shows_the_latest_test_averages_a_chart_and_results() {
        let path =
            std::env::temp_dir().join(format!("bandwise-app-{}-speed.sqlite", std::process::id()));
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

        let empty = load(&store, &now, true).expect("empty");
        assert!(empty.running);
        assert_eq!(empty.download.value, "–");
        assert_eq!(empty.download.caption, "No tests in the last 30 days");
        assert_eq!(empty.chart_hint, Some("Run a test to start the history."));
        assert!(empty.chart.is_none() && empty.results.is_empty());

        let add = |days_ago: f64, down_mbps: f64, up_mbps: f64| {
            store
                .add_speed_test(&SpeedTest {
                    date: seconds - days_ago * 86_400.0,
                    down_bps: down_mbps * 1e6,
                    up_bps: up_mbps * 1e6,
                    latency_ms: 18.6,
                    rpm: 412.4,
                })
                .expect("test");
        };
        add(0.5, 90.0, 30.0);
        let one = load(&store, &now, false).expect("one");
        assert_eq!(one.chart_hint, Some("Run another test to see a trend."));
        assert!(one.chart.is_none());

        add(3.0, 70.0, 20.0);
        add(45.0, 10.0, 1.0);
        let tests = load(&store, &now, false).expect("tests");
        assert_eq!(tests.download.value, "90.0 Mbps");
        assert_eq!(tests.download.caption, "30-day average 80.0 Mbps");
        assert_eq!(tests.upload.caption, "30-day average 25.0 Mbps");
        assert_eq!(tests.latency_text, "19 ms");
        assert_eq!(tests.responsiveness_text, "412 RPM");
        assert_eq!(tests.results.len(), 3);
        assert_eq!(tests.results[0].date_text, "4 Dec 2026, 12:00\u{202F}AM");
        let chart = tests.chart.expect("chart");
        assert_eq!(chart.slots, 3);
        assert_eq!(chart.points[0].down_text, "10.0 Mbps");
        assert_eq!(chart.points[2].down, 11_250_000);
        assert_eq!(
            chart.y_ticks.last().map(|tick| tick.value),
            Some(12_500_000.0)
        );
        assert_eq!(chart.x_marks.len(), 3);
        drop(store);
        remove();
    }

    #[cfg(unix)]
    #[test]
    fn the_runner_parses_a_result_and_reports_a_failed_run() {
        let runner = Runner::default();
        let json = r#"{"dl_throughput": 5e7, "ul_throughput": 1e7, "base_rtt": 12.5, "responsiveness": 900}"#;
        let test = runner.run("/bin/echo", &[json], 100.0).expect("result");
        assert_eq!((test.down_bps, test.up_bps, test.date), (5e7, 1e7, 100.0));
        assert!(runner.run("/bin/echo", &["{}"], 100.0).is_err());
        assert!(runner.run("/nonexistent/program", &[], 100.0).is_err());
        assert!(!runner.is_running());
    }

    /// Uses about 80 MB of data: `cargo test -p bandwise -- --ignored real_speed_test`.
    #[test]
    #[ignore = "downloads and uploads about 80 MB"]
    fn real_speed_test_gives_a_result() {
        let (program, arguments) = NETWORK_QUALITY;
        let test = Runner::default()
            .run(program, arguments, 0.0)
            .expect("result");
        assert!(test.down_bps > 0.0 && test.up_bps > 0.0, "{test:?}");
    }

    #[cfg(unix)]
    #[test]
    fn one_test_at_a_time_and_stop_ends_it() {
        let runner = Arc::new(Runner::default());
        let background = runner.clone();
        let started = Instant::now();
        let first = std::thread::spawn(move || background.run("/bin/sleep", &["30"], 0.0));
        while lock(&runner.child).is_none() {
            assert!(started.elapsed() < Duration::from_secs(5), "never started");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(runner.is_running());
        assert_eq!(
            runner.run("/bin/echo", &["{}"], 0.0),
            Err("A speed test is already running.".to_string())
        );
        runner.stop();
        assert!(first.join().expect("thread").is_err());
        assert!(started.elapsed() < Duration::from_secs(10));
        assert!(!runner.is_running());
    }
}
