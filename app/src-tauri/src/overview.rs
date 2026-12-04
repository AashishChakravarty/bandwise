//! The Overview screen's data: period totals, the last 30 days, today's top apps and the insights.

use std::fmt::Display;

use bandwise_core::{
    AppUsage, Grain, Insight, InsightInput, NO_END, Store, date_key, format_bytes, make_insights,
};
use chrono::{DateTime, Datelike, Days, NaiveDate, TimeZone};
use serde::Serialize;

use crate::charts::{self, Chart};

const TOP_APPS: usize = 6;
const COSTLY_APPS: usize = 3;
const DAILY_CHART_DAYS: u64 = 30;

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
    pub total: i64,
    pub total_text: String,
}

/// Shown while the connection is costly: what such connections carried today, and for which apps.
#[derive(Debug, Serialize)]
pub struct Costly {
    pub detail: String,
    pub apps: Vec<AppRow>,
}

/// Everything the Overview screen shows from stored history.
#[derive(Debug, Serialize)]
pub struct Overview {
    pub today: Total,
    pub week: Total,
    pub week_daily_average_text: String,
    pub month: Total,
    /// Bytes per day over the last 30 days.
    pub daily: Chart,
    pub top_apps: Vec<AppRow>,
    pub insights: Vec<Insight>,
    pub costly: Option<Costly>,
}

fn app_rows(apps: &[AppUsage], count: usize) -> Vec<AppRow> {
    apps.iter()
        .take(count)
        .map(|app| AppRow {
            app: app.app.clone(),
            total: app.total(),
            total_text: format_bytes(app.total()),
        })
        .collect()
}

/// Reads the Overview data as of `now`; day boundaries follow its time zone. The monthly limit (in
/// gigabytes, 0 for none) feeds the month's forecast insight. `costly_reason` says why the current
/// connection is costly, if it is.
pub fn load<Tz: TimeZone>(
    store: &Store,
    now: &DateTime<Tz>,
    monthly_limit_gb: f64,
    costly_reason: Option<&str>,
) -> Result<Overview, String> {
    let today = now.date_naive();
    let days_ago = |days: u64| date_key(today.checked_sub_days(Days::new(days)).unwrap_or(today));
    let tomorrow = date_key(today.checked_add_days(Days::new(1)).unwrap_or(today));
    let today_key = date_key(today);
    let month_start = today.with_day(1).unwrap_or(today);
    let total = |from: &str| -> Result<Total, String> {
        let rows = store
            .totals(Grain::Day, from, &tomorrow, None)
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
    };

    let week = total(&days_ago(6))?;
    let apps_today = store
        .usage_by_app(&today_key, &tomorrow, false)
        .map_err(text)?;
    let top_apps = app_rows(&apps_today, TOP_APPS);
    let costly = costly_reason
        .map(|reason| {
            let apps = store
                .usage_by_app(&today_key, &tomorrow, true)
                .map_err(text)?;
            let used = apps
                .iter()
                .fold(0i64, |sum, app| sum.saturating_add(app.total()));
            Ok::<_, String>(Costly {
                detail: format!(
                    "{reason} · {} used on costly connections today",
                    format_bytes(used)
                ),
                apps: app_rows(&apps, COSTLY_APPS),
            })
        })
        .transpose()?;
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
        today: total(&today_key)?,
        week_daily_average_text: format_bytes(week.rx.saturating_add(week.tx) / 7),
        week,
        month: total(&date_key(month_start))?,
        daily: charts::daily(store, today, DAILY_CHART_DAYS, None)?,
        top_apps,
        insights,
        costly,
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
        let overview = load(&store, &now, 0.0, None).expect("overview");
        assert!(overview.costly.is_none());
        let limited = load(&store, &now, 0.001, Some("Low Data Mode")).expect("overview");
        let costly = limited.costly.expect("costly");
        assert_eq!(
            costly.detail,
            "Low Data Mode · 1.5 KB used on costly connections today"
        );
        assert_eq!(costly.apps[0].app, "Zoom");
        assert_eq!(costly.apps.len(), 2);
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
