//! Chart data for the interface: usage per day and per hour, peak speed per hour, live speed and the
//! weekly heatmap. Every value comes with its display text and every chart with its axis ticks, so the
//! interface only draws.

use std::collections::HashMap;
use std::fmt::Display;

use bandwise_core::{
    Grain, NO_END, Store, Tick, UsageTotal, axis_ticks, clock_hour, date_key, format_bytes,
    format_rate,
};
use chrono::{DateTime, Datelike, Days, Local, NaiveDate, Timelike};
use serde::Serialize;

const TICK_COUNT: u32 = 4;
const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const HEAT_LEVELS: f64 = 5.0;

/// Live samples kept and drawn: five minutes at one every two seconds.
pub const LIVE_SAMPLES: usize = 150;

/// The values at one position along a chart, with their display text.
#[derive(Debug, Serialize)]
pub struct Point {
    /// The position along the x axis, from 0 to the chart's `slots` - 1.
    pub slot: usize,
    pub label: String,
    pub down: i64,
    pub up: i64,
    pub down_text: String,
    pub up_text: String,
    /// Download plus upload, for charts of bytes; rates have no total.
    pub total_text: Option<String>,
}

/// A label under one position of the x axis.
#[derive(Debug, Serialize)]
pub struct Mark {
    pub slot: usize,
    pub label: String,
}

/// A download and upload series over evenly spaced slots.
#[derive(Debug, Serialize)]
pub struct Chart {
    pub slots: usize,
    pub points: Vec<Point>,
    pub x_marks: Vec<Mark>,
    /// Value axis ticks from zero; the last one is the top of the chart.
    pub y_ticks: Vec<Tick>,
    /// The chart in a sentence, for people who cannot see it.
    pub summary: String,
}

/// One weekday and hour of the heatmap.
#[derive(Debug, Serialize)]
pub struct HeatCell {
    /// 0 for no data, then 1 (least) to 5 (most).
    pub level: u8,
    pub label: String,
    pub value_text: String,
}

/// A weekday's 24 hours.
#[derive(Debug, Serialize)]
pub struct HeatRow {
    pub day: &'static str,
    pub cells: Vec<HeatCell>,
}

/// Usage by weekday and hour, Sunday first.
#[derive(Debug, Serialize)]
pub struct Heatmap {
    pub rows: Vec<HeatRow>,
    /// The 24 hours' axis labels.
    pub hours: Vec<String>,
    pub summary: String,
}

/// One live speed reading in bytes per second.
#[derive(Debug, Clone)]
pub struct Sample {
    pub at: DateTime<Local>,
    pub down: i64,
    pub up: i64,
}

/// Turns a store error into the message the interface shows.
pub fn text(error: impl Display) -> String {
    format!("Could not read history: {error}")
}

fn days_before(day: NaiveDate, days: u64) -> NaiveDate {
    day.checked_sub_days(Days::new(days)).unwrap_or(day)
}

/// The day after `day`.
pub fn next_day(day: NaiveDate) -> NaiveDate {
    day.checked_add_days(Days::new(1)).unwrap_or(day)
}

fn usage_point(slot: usize, label: String, row: Option<&UsageTotal>) -> Point {
    let (rx, tx) = row.map_or((0, 0), |row| (row.rx, row.tx));
    Point {
        slot,
        label,
        down: rx,
        up: tx,
        down_text: format_bytes(rx),
        up_text: format_bytes(tx),
        total_text: Some(format_bytes(rx.saturating_add(tx))),
    }
}

fn usage_chart(points: Vec<Point>, x_marks: Vec<Mark>, span: &str) -> Chart {
    let total = |point: &Point| point.down.saturating_add(point.up);
    let sum = points
        .iter()
        .fold(0i64, |sum, point| sum.saturating_add(total(point)));
    let summary = match points.iter().max_by_key(|point| total(point)) {
        Some(busiest) if sum > 0 => format!(
            "{} {span}. Busiest: {}, {}.",
            format_bytes(sum),
            busiest.label,
            format_bytes(total(busiest))
        ),
        _ => format!("No usage {span}."),
    };
    let highest = points.iter().map(total).max().unwrap_or(0);
    Chart {
        slots: points.len(),
        y_ticks: axis_ticks(highest as f64, false, false, TICK_COUNT),
        points,
        x_marks,
        summary,
    }
}

/// Bytes per day for the `days` days ending today, zero-filled, oldest first; optionally for one app.
pub fn daily(
    store: &Store,
    today: NaiveDate,
    days: u64,
    app: Option<&str>,
) -> Result<Chart, String> {
    let start = days_before(today, days.saturating_sub(1));
    let rows = store
        .totals(Grain::Day, &date_key(start), NO_END, app)
        .map_err(text)?;
    let by_key: HashMap<&str, &UsageTotal> =
        rows.iter().map(|row| (row.key.as_str(), row)).collect();
    let stride = (days / 6).max(1) as usize;
    let mut points = Vec::new();
    let mut x_marks = Vec::new();
    for (slot, day) in start.iter_days().take(days as usize).enumerate() {
        let row = by_key.get(date_key(day).as_str()).copied();
        points.push(usage_point(slot, day.format("%a %-d %b").to_string(), row));
        if slot % stride == 0 {
            x_marks.push(Mark {
                slot,
                label: day.format("%-d %b").to_string(),
            });
        }
    }
    Ok(usage_chart(
        points,
        x_marks,
        &format!("in the last {days} days"),
    ))
}

fn hour_marks() -> Vec<Mark> {
    (0..24)
        .step_by(3)
        .map(|hour| Mark {
            slot: hour,
            label: clock_hour(hour),
        })
        .collect()
}

/// Bytes per hour of one day, zero-filled; optionally for one app.
pub fn hourly(store: &Store, day: NaiveDate, app: Option<&str>) -> Result<Chart, String> {
    let day_key = date_key(day);
    let rows = store
        .totals(Grain::Hour, &day_key, &date_key(next_day(day)), app)
        .map_err(text)?;
    let by_key: HashMap<&str, &UsageTotal> =
        rows.iter().map(|row| (row.key.as_str(), row)).collect();
    let points = (0..24)
        .map(|hour| {
            usage_point(
                hour,
                format!("{} – {}", clock_hour(hour), clock_hour(hour + 1)),
                by_key.get(format!("{day_key} {hour:02}").as_str()).copied(),
            )
        })
        .collect();
    Ok(usage_chart(
        points,
        hour_marks(),
        &format!("on {}", day.format("%A, %-d %B")),
    ))
}

fn rate_point(slot: usize, label: String, down: i64, up: i64, bits: bool) -> Point {
    Point {
        slot,
        label,
        down,
        up,
        down_text: format_rate(down, bits),
        up_text: format_rate(up, bits),
        total_text: None,
    }
}

fn rate_ticks(points: &[Point], bits: bool) -> Vec<Tick> {
    let highest = points
        .iter()
        .map(|point| point.down.max(point.up))
        .max()
        .unwrap_or(0);
    axis_ticks(highest as f64, bits, true, TICK_COUNT)
}

/// The highest download and upload rate reached in each hour of a day; hours without samples are
/// left out.
pub fn peaks(store: &Store, day: NaiveDate, bits: bool) -> Result<Chart, String> {
    let rows = store
        .peaks(&date_key(day), &date_key(next_day(day)))
        .map_err(text)?;
    let points: Vec<Point> = rows
        .iter()
        .filter_map(|row| {
            let hour: usize = row.key.get(11..)?.parse().ok().filter(|hour| *hour < 24)?;
            Some(rate_point(hour, clock_hour(hour), row.rx, row.tx, bits))
        })
        .collect();
    let fastest =
        |pick: fn(&Point) -> i64| format_rate(points.iter().map(pick).max().unwrap_or(0), bits);
    let summary = if points.is_empty() {
        "No speed samples for this day.".to_string()
    } else {
        format!(
            "Peak download {}, peak upload {}.",
            fastest(|point| point.down),
            fastest(|point| point.up)
        )
    };
    Ok(Chart {
        slots: 24,
        y_ticks: rate_ticks(&points, bits),
        points,
        x_marks: hour_marks(),
        summary,
    })
}

/// The fewest samples between two minute labels on the live chart, so the labels never overlap.
const MIN_MARK_GAP: usize = LIVE_SAMPLES / 6;

/// Live speed over the last five minutes; the newest sample sits at the right edge.
pub fn live<'a>(samples: impl ExactSizeIterator<Item = &'a Sample>, bits: bool) -> Chart {
    let first_slot = LIVE_SAMPLES.saturating_sub(samples.len());
    let mut x_marks = Vec::new();
    let mut minute = None;
    let points: Vec<Point> = samples
        .enumerate()
        .map(|(index, sample)| {
            let slot = first_slot + index;
            if minute
                .replace(sample.at.minute())
                .is_some_and(|last| last != sample.at.minute())
                // After a pause (sleep, the app in the background) minutes change within a few samples.
                && x_marks
                    .last()
                    .is_none_or(|mark: &Mark| slot - mark.slot >= MIN_MARK_GAP)
            {
                x_marks.push(Mark {
                    slot,
                    label: sample.at.format("%-I:%M\u{202F}%p").to_string(),
                });
            }
            rate_point(
                slot,
                sample.at.format("%-I:%M:%S\u{202F}%p").to_string(),
                sample.down,
                sample.up,
                bits,
            )
        })
        .collect();
    let summary = match points.last() {
        Some(now) => format!("Now download {}, upload {}.", now.down_text, now.up_text),
        None => "No speed samples yet.".to_string(),
    };
    Chart {
        slots: LIVE_SAMPLES,
        y_ticks: rate_ticks(&points, bits),
        points,
        x_marks,
        summary,
    }
}

/// The samples in the menu bar popover's chart: one minute, at a sample every two seconds.
pub const RECENT_SAMPLES: usize = 30;
/// A round value on the speed axis is left out at or above this part of the peak, where its label
/// would crowd the peak's.
const PEAK_CLEARANCE: f64 = 0.85;

/// Live speed over the last minute, for the menu bar popover. The newest sample sits at the right
/// edge, the speed axis ends at the highest rate of that minute, and the time axis counts back from
/// now.
pub fn recent<'a>(samples: impl ExactSizeIterator<Item = &'a Sample>, bits: bool) -> Chart {
    let older = samples.len().saturating_sub(RECENT_SAMPLES);
    let first_slot = RECENT_SAMPLES - (samples.len() - older);
    let points: Vec<Point> = samples
        .skip(older)
        .enumerate()
        .map(|(index, sample)| {
            rate_point(
                first_slot + index,
                sample.at.format("%-I:%M:%S\u{202F}%p").to_string(),
                sample.down,
                sample.up,
                bits,
            )
        })
        .collect();
    let peak = points
        .iter()
        .map(|point| point.down.max(point.up))
        .max()
        .unwrap_or(0);
    let mut y_ticks: Vec<Tick> = axis_ticks(peak as f64, bits, true, TICK_COUNT)
        .into_iter()
        .filter(|tick| tick.value < peak as f64 * PEAK_CLEARANCE)
        .collect();
    y_ticks.push(Tick {
        value: peak as f64,
        label: format_rate(peak, bits),
    });
    let summary = match points.last() {
        Some(now) => format!("Now download {}, upload {}.", now.down_text, now.up_text),
        None => "No speed samples yet.".to_string(),
    };
    let mark = |slot: usize, label: &str| Mark {
        slot,
        label: label.to_string(),
    };
    Chart {
        slots: RECENT_SAMPLES,
        y_ticks,
        points,
        x_marks: vec![
            mark(0, "1 min ago"),
            mark(RECENT_SAMPLES / 2 - 1, "30 s ago"),
            mark(RECENT_SAMPLES - 1, "now"),
        ],
        summary,
    }
}

/// Bytes by weekday and hour over the `weeks` weeks ending today.
pub fn heatmap(store: &Store, today: NaiveDate, weeks: u64) -> Result<Heatmap, String> {
    let start = days_before(today, (weeks * 7).saturating_sub(1));
    let rows = store
        .totals(Grain::Hour, &date_key(start), NO_END, None)
        .map_err(text)?;
    let mut bytes = [[0i64; 24]; 7];
    for row in &rows {
        let day = row
            .key
            .get(..10)
            .and_then(|day| NaiveDate::parse_from_str(day, "%Y-%m-%d").ok());
        let hour = row
            .key
            .get(11..)
            .and_then(|hour| hour.parse::<usize>().ok());
        if let (Some(day), Some(hour)) = (day, hour)
            && let Some(cell) = bytes[day.weekday().num_days_from_sunday() as usize].get_mut(hour)
        {
            *cell = cell.saturating_add(row.total());
        }
    }
    let peak = bytes.iter().flatten().copied().max().unwrap_or(0);
    let mut busiest = None;
    let rows = WEEKDAYS
        .iter()
        .zip(&bytes)
        .map(|(&day, hours)| HeatRow {
            day,
            cells: hours
                .iter()
                .enumerate()
                .map(|(hour, &used)| {
                    let cell = HeatCell {
                        level: heat_level(used, peak),
                        label: format!("{day} {}", clock_hour(hour)),
                        value_text: format_bytes(used),
                    };
                    if used == peak && peak > 0 && busiest.is_none() {
                        busiest = Some(format!("{}: {}", cell.label, cell.value_text));
                    }
                    cell
                })
                .collect(),
        })
        .collect();
    Ok(Heatmap {
        rows,
        hours: (0..24).map(clock_hour).collect(),
        summary: match busiest {
            Some(busiest) => format!("Busiest hour of the week is {busiest}."),
            None => format!("No usage in the last {weeks} weeks."),
        },
    })
}

fn heat_level(used: i64, peak: i64) -> u8 {
    if used <= 0 || peak <= 0 {
        return 0;
    }
    ((used as f64 / peak as f64 * HEAT_LEVELS) as u8 + 1).min(HEAT_LEVELS as u8)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use chrono::TimeZone;
    use std::path::PathBuf;

    /// A store in a fresh temporary file, removed again when dropped.
    pub(crate) struct TempStore {
        pub store: Store,
        path: PathBuf,
    }

    impl TempStore {
        pub(crate) fn new(name: &str) -> TempStore {
            let path = std::env::temp_dir()
                .join(format!("bandwise-app-{}-{name}.sqlite", std::process::id()));
            remove_files(&path);
            TempStore {
                store: Store::open(&path).expect("store"),
                path,
            }
        }

        pub(crate) fn add(&self, hour: &str, app: &str, rx: i64, tx: i64) {
            self.store
                .add_usage(hour, &[(app, rx, tx)], false)
                .expect("usage");
        }
    }

    fn remove_files(path: &std::path::Path) {
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
        }
    }

    impl Drop for TempStore {
        fn drop(&mut self) {
            remove_files(&self.path);
        }
    }

    pub(crate) fn day(year: i32, month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(year, month, day).expect("date")
    }

    #[test]
    fn daily_bars_are_zero_filled_and_labelled() {
        let temp = TempStore::new("daily");
        temp.add("2026-12-04 09", "Safari", 3 << 20, 1 << 20);
        temp.add("2026-12-04 10", "Mail", 1 << 20, 0);
        temp.add("2026-11-05 23", "Safari", 1 << 20, 0);
        temp.add("2026-11-04 23", "Safari", 9 << 20, 0);

        let chart = daily(&temp.store, day(2026, 12, 4), 30, None).expect("chart");
        assert_eq!(chart.slots, 30);
        assert_eq!(chart.points[0].label, "Thu 5 Nov");
        assert_eq!(chart.points[0].down, 1 << 20);
        assert_eq!(chart.points[1].total_text.as_deref(), Some("0 B"));
        assert_eq!(chart.points[29].label, "Fri 4 Dec");
        assert_eq!(chart.points[29].total_text.as_deref(), Some("5.0 MB"));
        let marks: Vec<&str> = chart
            .x_marks
            .iter()
            .map(|mark| mark.label.as_str())
            .collect();
        assert_eq!(
            marks,
            ["5 Nov", "10 Nov", "15 Nov", "20 Nov", "25 Nov", "30 Nov"]
        );
        assert_eq!(
            chart.y_ticks.last().map(|tick| tick.label.as_str()),
            Some("6 MB")
        );
        assert_eq!(
            chart.summary,
            "6.0 MB in the last 30 days. Busiest: Fri 4 Dec, 5.0 MB."
        );

        let mail = daily(&temp.store, day(2026, 12, 4), 30, Some("Mail")).expect("chart");
        assert_eq!(mail.points[29].down, 1 << 20);
        assert_eq!(mail.points[0].down, 0);
    }

    #[test]
    fn hourly_bars_cover_one_day() {
        let temp = TempStore::new("hourly");
        temp.add("2026-12-04 09", "Safari", 2048, 1024);
        temp.add("2026-12-05 00", "Safari", 4096, 0);
        temp.add("2026-12-03 23", "Safari", 4096, 0);

        let chart = hourly(&temp.store, day(2026, 12, 4), None).expect("chart");
        assert_eq!(chart.slots, 24);
        assert_eq!(chart.points[9].label, "9\u{202F}AM – 10\u{202F}AM");
        assert_eq!(chart.points[9].total_text.as_deref(), Some("3.0 KB"));
        assert_eq!(chart.points[23].label, "11\u{202F}PM – 12\u{202F}AM");
        assert!(
            chart
                .points
                .iter()
                .all(|point| point.slot == 9 || point.down == 0)
        );
        assert_eq!(chart.x_marks.len(), 8);
        assert!(chart.summary.starts_with("3.0 KB on Friday, 4 December."));
        let empty = hourly(&temp.store, day(2026, 12, 1), None).expect("chart");
        assert_eq!(empty.summary, "No usage on Tuesday, 1 December.");
    }

    #[test]
    fn peaks_keep_only_hours_with_samples_and_follow_the_unit() {
        let temp = TempStore::new("peaks");
        temp.store
            .record_peak("2026-12-04 07", 250_000, 1_000)
            .expect("peak");
        temp.store
            .record_peak("2026-12-04 21", 125_000, 50_000)
            .expect("peak");
        temp.store
            .record_peak("2026-12-05 01", 900_000, 0)
            .expect("peak");

        let bits = peaks(&temp.store, day(2026, 12, 4), true).expect("chart");
        let slots: Vec<usize> = bits.points.iter().map(|point| point.slot).collect();
        assert_eq!(slots, [7, 21]);
        assert_eq!(bits.points[0].down_text, "2.0 Mbps");
        assert_eq!(bits.points[0].total_text, None);
        assert_eq!(
            bits.y_ticks.last().map(|tick| tick.label.as_str()),
            Some("2 Mbps")
        );
        assert_eq!(
            bits.summary,
            "Peak download 2.0 Mbps, peak upload 400 Kbps."
        );

        let bytes = peaks(&temp.store, day(2026, 12, 4), false).expect("chart");
        assert_eq!(bytes.points[0].down_text, "244 KB/s");
        let none = peaks(&temp.store, day(2026, 12, 3), true).expect("chart");
        assert!(none.points.is_empty());
        assert_eq!(none.summary, "No speed samples for this day.");
    }

    #[test]
    fn live_chart_ends_at_the_right_edge_and_marks_each_new_minute() {
        let at = |second: u32| {
            Local
                .with_ymd_and_hms(2026, 12, 4, 14, 51 + second / 60, second % 60)
                .single()
                .expect("time")
        };
        let samples: Vec<Sample> = (0..40)
            .map(|index| Sample {
                at: at(index * 2),
                down: i64::from(index) * 1000,
                up: 500,
            })
            .collect();

        let chart = live(samples.iter(), true);
        assert_eq!(chart.slots, LIVE_SAMPLES);
        assert_eq!(chart.points.len(), 40);
        assert_eq!(chart.points[0].slot, 110);
        assert_eq!(chart.points[39].slot, 149);
        assert_eq!(chart.points[0].label, "2:51:00\u{202F}PM");
        assert_eq!(chart.x_marks.len(), 1);
        assert_eq!(chart.x_marks[0].slot, 140);
        assert_eq!(chart.x_marks[0].label, "2:52\u{202F}PM");
        assert_eq!(chart.summary, "Now download 312 Kbps, upload 4.0 Kbps.");
        assert_eq!(live([].iter(), true).summary, "No speed samples yet.");

        let paused = [0, 2, 240, 360, 480].map(|second| Sample {
            at: at(second),
            down: 0,
            up: 0,
        });
        assert_eq!(live(paused.iter(), true).x_marks.len(), 1);
    }

    #[test]
    fn recent_chart_covers_the_last_minute_and_tops_out_at_its_peak() {
        let at = |second: u32| {
            Local
                .with_ymd_and_hms(2026, 12, 4, 14, 51 + second / 60, second % 60)
                .single()
                .expect("time")
        };
        let samples: Vec<Sample> = (0..40)
            .map(|index| Sample {
                at: at(index * 2),
                down: i64::from(index) * 1000,
                up: 500,
            })
            .collect();

        let chart = recent(samples.iter(), true);
        assert_eq!(chart.slots, RECENT_SAMPLES);
        assert_eq!(chart.points.len(), 30);
        assert_eq!((chart.points[0].slot, chart.points[0].down), (0, 10_000));
        assert_eq!(chart.points[29].slot, 29);
        let ticks: Vec<(f64, &str)> = chart
            .y_ticks
            .iter()
            .map(|tick| (tick.value, tick.label.as_str()))
            .collect();
        // The peak is 312 Kbps; the round value at 300 Kbps is too close to it to be shown.
        assert_eq!(
            ticks,
            [
                (0.0, "0"),
                (12_500.0, "100 Kbps"),
                (25_000.0, "200 Kbps"),
                (39_000.0, "312 Kbps")
            ]
        );
        let marks: Vec<(usize, &str)> = chart
            .x_marks
            .iter()
            .map(|mark| (mark.slot, mark.label.as_str()))
            .collect();
        assert_eq!(marks, [(0, "1 min ago"), (14, "30 s ago"), (29, "now")]);
        assert_eq!(chart.summary, "Now download 312 Kbps, upload 4.0 Kbps.");

        assert_eq!(recent(samples[..5].iter(), true).points[0].slot, 25);
        let none = recent([].iter(), true);
        assert_eq!(none.summary, "No speed samples yet.");
        assert_eq!(none.y_ticks.len(), 1);
    }

    #[test]
    fn heatmap_sums_by_weekday_and_hour_over_the_window() {
        let temp = TempStore::new("heatmap");
        temp.add("2026-12-04 21", "Safari", 600, 0);
        temp.add("2026-11-27 21", "Safari", 400, 0);
        temp.add("2026-12-02 08", "Mail", 100, 0);
        temp.add("2026-11-06 21", "Safari", 5000, 0);

        let map = heatmap(&temp.store, day(2026, 12, 4), 4).expect("heatmap");
        assert_eq!(map.rows.len(), 7);
        assert_eq!(map.rows[0].day, "Sun");
        let friday = &map.rows[5].cells[21];
        assert_eq!(friday.label, "Fri 9\u{202F}PM");
        assert_eq!(friday.value_text, "1000 B");
        assert_eq!(friday.level, 5);
        assert_eq!(map.rows[3].cells[8].level, 1);
        assert_eq!(map.rows[3].cells[9].level, 0);
        assert_eq!(map.hours.len(), 24);
        assert_eq!(
            map.summary,
            "Busiest hour of the week is Fri 9\u{202F}PM: 1000 B."
        );
    }

    #[test]
    fn heat_levels_split_the_range_in_five() {
        assert_eq!(heat_level(0, 100), 0);
        assert_eq!(heat_level(1, 100), 1);
        assert_eq!(heat_level(19, 100), 1);
        assert_eq!(heat_level(20, 100), 2);
        assert_eq!(heat_level(99, 100), 5);
        assert_eq!(heat_level(100, 100), 5);
    }
}
