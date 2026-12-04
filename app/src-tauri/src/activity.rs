//! The Activity screen's data: one day's usage and peak speed by hour, and the weekly pattern.

use bandwise_core::{Store, date_key, format_bytes, format_rate};
use chrono::{Days, NaiveDate};
use serde::Serialize;

use crate::charts::{self, Chart, Heatmap, next_day};

const HEATMAP_WEEKS: u64 = 4;

/// Everything the Activity screen shows for one day.
#[derive(Debug, Serialize)]
pub struct Activity {
    /// The day shown, as a day key.
    pub day: String,
    pub title: String,
    pub is_today: bool,
    /// The day keys the stepper moves to; there is no day after today.
    pub previous: String,
    pub next: Option<String>,
    pub usage_subtitle: String,
    pub hourly: Chart,
    pub peak_down_text: Option<String>,
    pub peak_up_text: Option<String>,
    pub peaks: Chart,
    pub heatmap: Heatmap,
}

/// Reads the screen for `day` (a `yyyy-MM-dd` key, or today when there is none). A day after today
/// shows today.
pub fn load(
    store: &Store,
    today: NaiveDate,
    day: Option<&str>,
    bits: bool,
) -> Result<Activity, String> {
    let day = match day {
        Some(key) => NaiveDate::parse_from_str(key, "%Y-%m-%d")
            .map_err(|_| "Unknown day.".to_string())?
            .min(today),
        None => today,
    };
    let is_today = day == today;
    let hourly = charts::hourly(store, day, None)?;
    let peaks = charts::peaks(store, day, bits)?;
    let used = hourly.points.iter().fold(0i64, |sum, point| {
        sum.saturating_add(point.down).saturating_add(point.up)
    });
    let fastest = |pick: fn(&charts::Point) -> i64| {
        peaks
            .points
            .iter()
            .map(pick)
            .max()
            .map(|rate| format_rate(rate, bits))
    };
    Ok(Activity {
        day: date_key(day),
        title: if is_today {
            "Today".to_string()
        } else {
            day.format("%-d %b %Y").to_string()
        },
        is_today,
        previous: date_key(day.checked_sub_days(Days::new(1)).unwrap_or(day)),
        next: (!is_today).then(|| date_key(next_day(day))),
        usage_subtitle: format!("{} on {}", format_bytes(used), day.format("%A, %-d %B")),
        peak_down_text: fastest(|point| point.down),
        peak_up_text: fastest(|point| point.up),
        hourly,
        peaks,
        heatmap: charts::heatmap(store, today, HEATMAP_WEEKS)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::charts::tests::{TempStore, day};

    #[test]
    fn shows_the_chosen_day_and_never_a_future_one() {
        let temp = TempStore::new("activity");
        temp.add("2026-12-03 09", "Safari", 2048, 1024);
        temp.store
            .record_peak("2026-12-03 09", 250_000, 1_000)
            .expect("peak");
        let today = day(2026, 12, 4);
        let load = |key: Option<&str>| load(&temp.store, today, key, true);

        let now = load(None).expect("today");
        assert!(now.is_today);
        assert_eq!(
            (now.title.as_str(), now.day.as_str()),
            ("Today", "2026-12-04")
        );
        assert_eq!(now.previous, "2026-12-03");
        assert_eq!(now.next, None);
        assert_eq!(now.usage_subtitle, "0 B on Friday, 4 December");
        assert_eq!(now.peak_down_text, None);

        let before = load(Some("2026-12-03")).expect("yesterday");
        assert_eq!(before.title, "3 Dec 2026");
        assert_eq!(before.next.as_deref(), Some("2026-12-04"));
        assert_eq!(before.usage_subtitle, "3.0 KB on Thursday, 3 December");
        assert_eq!(before.peak_down_text.as_deref(), Some("2.0 Mbps"));
        assert_eq!(before.peak_up_text.as_deref(), Some("8.0 Kbps"));

        assert!(load(Some("2027-01-01")).expect("future").is_today);
        for bad in ["yesterday", "2026-13-01", "", "2026-12-03' OR 1=1"] {
            assert!(load(Some(bad)).is_err(), "{bad}");
        }
    }
}
