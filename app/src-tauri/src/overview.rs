//! The Overview screen's data: period totals, today's peak speed, the last 30 days, today's top apps
//! and the insights.

use std::fmt::Display;

use bandwise_core::{
    AppUsage, Grain, Insight, InsightInput, NO_END, Store, date_key, format_bytes, format_limit,
    format_rate, make_insights,
};
use chrono::{DateTime, Datelike, Days, NaiveDate, TimeZone};
use serde::Serialize;

use crate::charts::{self, Chart};

pub const TOP_APPS: usize = 6;
const DAILY_CHART_DAYS: u64 = 30;
const GIGABYTE: f64 = (1u64 << 30) as f64;

/// Bytes received and sent over a period, with display text.
#[derive(Debug, Serialize)]
pub struct Total {
    pub rx: i64,
    pub tx: i64,
    pub total_text: String,
    pub rx_text: String,
    pub tx_text: String,
}

/// One app's bytes for today.
#[derive(Debug, Serialize)]
pub struct AppRow {
    pub app: String,
    pub rx: i64,
    pub tx: i64,
    pub total: i64,
    pub total_text: String,
    pub rx_text: String,
    pub tx_text: String,
}

/// How far the month's usage is into the monthly limit.
#[derive(Debug, Serialize)]
pub struct LimitUse {
    /// Used bytes over the limit; above 1 once the limit is passed.
    pub fraction: f64,
    pub percent_text: String,
    pub limit_text: String,
}

/// The fastest download today.
#[derive(Debug, Serialize)]
pub struct Peak {
    pub rate_text: String,
    pub hour_text: String,
}

/// Everything the Overview screen shows from stored history.
#[derive(Debug, Serialize)]
pub struct Overview {
    pub today: Total,
    pub week: Total,
    pub week_daily_average_text: String,
    pub month: Total,
    /// `None` when no monthly limit is set.
    pub month_limit: Option<LimitUse>,
    /// `None` before today's first speed sample.
    pub peak: Option<Peak>,
    /// Bytes per day over the last 30 days.
    pub daily: Chart,
    pub top_apps: Vec<AppRow>,
    pub insights: Vec<Insight>,
}

/// The first `count` apps as rows.
pub fn app_rows(apps: &[AppUsage], count: usize) -> Vec<AppRow> {
    apps.iter()
        .take(count)
        .map(|app| AppRow {
            app: app.app.clone(),
            rx: app.rx,
            tx: app.tx,
            total: app.total(),
            total_text: format_bytes(app.total()),
            rx_text: format_bytes(app.rx),
            tx_text: format_bytes(app.tx),
        })
        .collect()
}

/// The month's usage against the monthly limit in gigabytes; `None` when the limit is 0 (off).
pub fn limit_use(month_bytes: i64, monthly_limit_gb: f64) -> Option<LimitUse> {
    (monthly_limit_gb > 0.0).then(|| {
        let fraction = month_bytes as f64 / (monthly_limit_gb * GIGABYTE);
        LimitUse {
            fraction,
            percent_text: format!("{}%", (fraction * 100.0).round() as i64),
            limit_text: format_limit(monthly_limit_gb),
        }
    })
}

/// Bytes received and sent from the day `from` up to and including `today`.
pub fn total(store: &Store, from: NaiveDate, today: NaiveDate) -> Result<Total, String> {
    let rows = store
        .totals(
            Grain::Day,
            &date_key(from),
            &date_key(charts::next_day(today)),
            None,
        )
        .map_err(text)?;
    let rx = rows
        .iter()
        .fold(0i64, |sum, row| sum.saturating_add(row.rx));
    let tx = rows
        .iter()
        .fold(0i64, |sum, row| sum.saturating_add(row.tx));
    Ok(Total {
        rx,
        tx,
        total_text: format_bytes(rx.saturating_add(tx)),
        rx_text: format_bytes(rx),
        tx_text: format_bytes(tx),
    })
}

/// Reads the Overview data as of `now`; day boundaries follow its time zone. The monthly limit (in
/// gigabytes, 0 for none) feeds the month's tile and forecast insight. Speeds are in bits per second
/// when `bits` is set.
pub fn load<Tz: TimeZone>(
    store: &Store,
    now: &DateTime<Tz>,
    monthly_limit_gb: f64,
    bits: bool,
) -> Result<Overview, String> {
    let today = now.date_naive();
    let days_ago = |days: u64| date_key(today.checked_sub_days(Days::new(days)).unwrap_or(today));
    let tomorrow = date_key(today.checked_add_days(Days::new(1)).unwrap_or(today));
    let today_key = date_key(today);
    let month_start = today.with_day(1).unwrap_or(today);
    let week = total(
        store,
        today.checked_sub_days(Days::new(6)).unwrap_or(today),
        today,
    )?;
    let month = total(store, month_start, today)?;
    let peak = charts::peaks(store, today, bits)?
        .points
        .into_iter()
        .max_by_key(|point| point.down)
        .map(|point| Peak {
            rate_text: format_rate(point.down, bits),
            hour_text: point.label,
        });
    let apps_today = store
        .usage_by_app(&today_key, &tomorrow, false)
        .map_err(text)?;
    let top_apps = app_rows(&apps_today, TOP_APPS);
    let history_start = month_start.min(today.checked_sub_days(Days::new(15)).unwrap_or(today));
    let insights = make_insights(&InsightInput {
        now: now.clone(),
        daily: store
            .totals(Grain::Day, &date_key(history_start), NO_END, None)
            .map_err(text)?,
        hourly: store
            .totals(Grain::Hour, &days_ago(7), NO_END, None)
            .map_err(text)?,
        apps_today,
        apps_week: store
            .usage_by_app(&days_ago(6), &tomorrow, false)
            .map_err(text)?,
        monthly_limit_gb,
        new_devices: new_device_count(store, now.timestamp() as f64)?,
    });

    Ok(Overview {
        today: total(store, today, today)?,
        week_daily_average_text: format_bytes(week.rx.saturating_add(week.tx) / 7),
        week,
        month_limit: limit_use(month.rx.saturating_add(month.tx), monthly_limit_gb),
        month,
        peak,
        daily: charts::daily(store, today, DAILY_CHART_DAYS, None)?,
        top_apps,
        insights,
    })
}

/// Today's total usage as text, for the menu bar.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn today_text(store: &Store, today: NaiveDate) -> Result<String, String> {
    let rows = store
        .totals(Grain::Day, &date_key(today), NO_END, None)
        .map_err(text)?;
    Ok(format_bytes(
        rows.iter()
            .fold(0i64, |sum, row| sum.saturating_add(row.total())),
    ))
}

/// Devices first seen in the last day, once there is more than a day of device history.
fn new_device_count(store: &Store, now: f64) -> Result<usize, String> {
    let devices = store.devices().map_err(text)?;
    let day_ago = now - 86_400.0;
    if !devices.iter().any(|device| device.first_seen < day_ago) {
        return Ok(0);
    }
    Ok(devices
        .iter()
        .filter(|device| device.first_seen >= day_ago)
        .count())
}

fn text(error: impl Display) -> String {
    format!("Could not read history: {error}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{FixedOffset, TimeZone};

    #[test]
    fn totals_cover_today_the_week_and_the_month() {
        let path = std::env::temp_dir().join(format!(
            "bandwise-app-{}-overview.sqlite",
            std::process::id()
        ));
        let remove = || {
            for suffix in ["", "-wal", "-shm"] {
                let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
            }
        };
        remove();
        let store = Store::open(&path).expect("store");
        let add = |hour: &str, app: &str, rx: i64| {
            store
                .add_usage(hour, &[(app, rx, 0)], false)
                .expect("usage");
        };
        add("2026-12-04 09", "Safari", 2048);
        add("2026-12-04 10", "Mail", 1024);
        add("2026-12-01 10", "Safari", 4096);
        add("2026-11-20 10", "Safari", 8192);
        let now = FixedOffset::east_opt(19_800)
            .and_then(|zone| zone.with_ymd_and_hms(2026, 12, 4, 12, 0, 0).single())
            .expect("date");

        store
            .add_usage(
                "2026-12-04 11",
                &[("Mail", 512, 0), ("Zoom", 1024, 0)],
                true,
            )
            .expect("costly usage");
        store
            .record_peak("2026-12-04 09", 250_000, 1_000)
            .expect("peak");
        store
            .record_peak("2026-12-04 10", 125_000, 9_000)
            .expect("peak");
        let overview = load(&store, &now, 0.0, true).expect("overview");
        assert!(overview.month_limit.is_none());
        let peak = overview.peak.as_ref().expect("peak");
        assert_eq!(
            (peak.rate_text.as_str(), peak.hour_text.as_str()),
            ("2.0 Mbps", "9\u{202f}AM")
        );
        let limited = load(&store, &now, 0.001, false).expect("overview");
        let limit = limited.month_limit.as_ref().expect("limit");
        assert_eq!(
            (limit.percent_text.as_str(), limit.limit_text.as_str()),
            ("1%", "1 MB")
        );
        assert!(format!("{:?}", limited.insights).contains("limit"));
        assert!(!format!("{:?}", overview.insights).contains("limit"));
        assert_eq!(
            today_text(&store, now.date_naive()).as_deref(),
            Ok("4.5 KB")
        );
        assert_eq!(overview.daily.points.len(), 30);
        assert_eq!(overview.daily.points[29].down, 4608);

        assert_eq!(overview.today.rx, 4608);
        assert_eq!(overview.today.total_text, "4.5 KB");
        assert_eq!(overview.week.rx, 8704);
        assert_eq!(overview.week_daily_average_text, "1.2 KB");
        assert_eq!(overview.month.rx, 8704);
        let apps: Vec<&str> = overview
            .top_apps
            .iter()
            .map(|app| app.app.as_str())
            .collect();
        assert_eq!(apps, ["Safari", "Mail", "Zoom"]);
        drop(store);
        remove();
    }
}
