//! Plain-language observations drawn from the usage history, written in English.

use chrono::{DateTime, Datelike, Days, Months, NaiveTime, TimeDelta, TimeZone};

use crate::core::{date_key, format_bytes};
use crate::store::{AppUsage, UsageTotal};

/// How an insight should be coloured.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Tone {
    Neutral,
    Good,
    Warning,
}

/// One observation: an icon name, a headline and a supporting line.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Insight {
    pub symbol: &'static str,
    pub title: String,
    pub detail: String,
    pub tone: Tone,
}

/// The history the insights are drawn from. Day boundaries follow the time zone of `now`.
#[derive(Debug, Clone)]
pub struct InsightInput<Tz: TimeZone> {
    pub now: DateTime<Tz>,
    /// Daily totals covering at least the last 15 days and the current month.
    pub daily: Vec<UsageTotal>,
    /// Hourly totals for the last 7 days.
    pub hourly: Vec<UsageTotal>,
    pub apps_today: Vec<AppUsage>,
    pub apps_week: Vec<AppUsage>,
    pub monthly_limit_gb: f64,
    /// Devices first seen in the last 24 hours.
    pub new_devices: usize,
}

/// The most useful observations first: the monthly limit, then trends, then notable apps and devices.
pub fn make_insights<Tz: TimeZone>(input: &InsightInput<Tz>) -> Vec<Insight> {
    let result: Vec<Insight> = [
        month_insight(input),
        week_insight(input),
        top_app_insight(input),
        busiest_hour_insight(input),
        upload_insight(input),
        device_insight(input),
    ]
    .into_iter()
    .flatten()
    .collect();
    if result.is_empty() {
        vec![insight(
            "hourglass",
            "Not enough data yet",
            "Insights appear after a day or two of tracking.",
            Tone::Neutral,
        )]
    } else {
        result
    }
}

const GIGABYTE: f64 = (1u64 << 30) as f64;
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

fn insight(
    symbol: &'static str,
    title: impl Into<String>,
    detail: impl Into<String>,
    tone: Tone,
) -> Insight {
    Insight {
        symbol,
        title: title.into(),
        detail: detail.into(),
        tone,
    }
}

fn sum(totals: &[UsageTotal], from: &str, to: &str) -> i64 {
    totals
        .iter()
        .filter(|total| total.key.as_str() >= from && total.key.as_str() < to)
        .fold(0, |sum, total| sum.saturating_add(total.total()))
}

fn month_insight<Tz: TimeZone>(input: &InsightInput<Tz>) -> Option<Insight> {
    let first = input.now.date_naive().with_day(1)?;
    let days_in_month = (first.checked_add_months(Months::new(1))? - first).num_days() as f64;
    // Midnight does not exist on a day whose clock change skips it; the month then starts an hour later.
    let start = (0..=1).find_map(|hour| {
        input
            .now
            .timezone()
            .from_local_datetime(&first.and_time(NaiveTime::from_hms_opt(hour, 0, 0)?))
            .earliest()
    })?;
    let used = sum(&input.daily, &date_key(first), "9999");
    let limit = input.monthly_limit_gb * GIGABYTE;
    let limit_text = format!("{} GB", format_limit(input.monthly_limit_gb));
    if limit > 0.0 && used as f64 >= limit {
        return Some(insight(
            "exclamationmark.triangle.fill",
            "Monthly limit passed",
            format!("{} used of your {limit_text} limit", format_bytes(used)),
            Tone::Warning,
        ));
    }
    let elapsed_days = input
        .now
        .clone()
        .signed_duration_since(start.clone())
        .num_milliseconds() as f64
        / 86_400_000.0;
    // Two days of data before projecting, so one heavy first morning does not dominate the forecast.
    if used <= 0 || elapsed_days < 2.0 {
        return None;
    }
    let per_day = used as f64 / elapsed_days;
    let projected = per_day * days_in_month;
    if limit > 0.0 && projected > limit {
        let until_crossing = TimeDelta::try_milliseconds((limit / per_day * 86_400_000.0) as i64)?;
        let crossing = start.checked_add_signed(until_crossing)?;
        return Some(insight(
            "chart.line.uptrend.xyaxis",
            format!(
                "On pace to pass your {limit_text} limit around {} {}",
                MONTHS[crossing.month0() as usize],
                crossing.day()
            ),
            format!(
                "{} used so far, about {} by month end",
                format_bytes(used),
                format_bytes(projected as i64)
            ),
            Tone::Warning,
        ));
    }
    let has_limit = limit > 0.0;
    Some(insight(
        "calendar",
        format!(
            "On pace for about {} this month",
            format_bytes(projected as i64)
        ),
        format!(
            "{} used so far{}",
            format_bytes(used),
            if has_limit {
                format!(", of your {limit_text} limit")
            } else {
                String::new()
            }
        ),
        if has_limit { Tone::Good } else { Tone::Neutral },
    ))
}

fn format_limit(gb: f64) -> String {
    if gb == gb.round() {
        format!("{gb:.0}")
    } else {
        format!("{gb:.1}")
    }
}

fn week_insight<Tz: TimeZone>(input: &InsightInput<Tz>) -> Option<Insight> {
    let today = input.now.date_naive();
    let last_week_start = date_key(today.checked_sub_days(Days::new(7))?);
    let previous_week_start = date_key(today.checked_sub_days(Days::new(14))?);
    let last_week = sum(&input.daily, &last_week_start, &date_key(today));
    let previous_week = sum(&input.daily, &previous_week_start, &last_week_start);
    if previous_week <= 0 || last_week <= 0 {
        return None;
    }
    let change = (last_week as f64 - previous_week as f64) / previous_week as f64 * 100.0;
    let detail = format!(
        "{} in the last 7 days, {} the week before",
        format_bytes(last_week),
        format_bytes(previous_week)
    );
    if change.abs() < 10.0 {
        return Some(insight(
            "equal.circle",
            "Usage steady week on week",
            detail,
            Tone::Neutral,
        ));
    }
    let rising = change > 0.0;
    Some(insight(
        if rising {
            "arrow.up.right.circle"
        } else {
            "arrow.down.right.circle"
        },
        format!(
            "Usage {} {:.0}% week on week",
            if rising { "up" } else { "down" },
            change.abs().round()
        ),
        detail,
        match (rising, change > 25.0) {
            (true, true) => Tone::Warning,
            (true, false) => Tone::Neutral,
            (false, _) => Tone::Good,
        },
    ))
}

fn top_app_insight<Tz: TimeZone>(input: &InsightInput<Tz>) -> Option<Insight> {
    let total = input
        .apps_today
        .iter()
        .fold(0i64, |sum, app| sum.saturating_add(app.total()));
    if total < 1 << 20 {
        return None;
    }
    // Reversed so that the first of several equal apps wins, as `max_by_key` keeps the last.
    let top = input
        .apps_today
        .iter()
        .rev()
        .max_by_key(|app| app.total())?;
    let share = top.total() as f64 / total as f64;
    if share < 0.3 {
        return None;
    }
    Some(insight(
        "app.badge",
        format!(
            "{} used {:.0}% of today's data",
            top.app,
            (share * 100.0).round()
        ),
        format!("{} of {}", format_bytes(top.total()), format_bytes(total)),
        Tone::Neutral,
    ))
}

fn busiest_hour_insight<Tz: TimeZone>(input: &InsightInput<Tz>) -> Option<Insight> {
    let mut by_hour = [0i64; 24];
    for total in &input.hourly {
        let hour = total
            .key
            .len()
            .checked_sub(2)
            .and_then(|at| total.key.get(at..))
            .and_then(|h| h.parse::<usize>().ok());
        if let Some(slot) = hour.and_then(|hour| by_hour.get_mut(hour)) {
            *slot = slot.saturating_add(total.total());
        }
    }
    let all = by_hour
        .iter()
        .fold(0i64, |sum, bytes| sum.saturating_add(*bytes));
    if all < 50 << 20 {
        return None;
    }
    let busiest = (0..24).rev().max_by_key(|hour| by_hour[*hour])?;
    let share = (by_hour[busiest] as f64 / all as f64 * 100.0).round();
    Some(insight(
        "clock",
        format!(
            "Busiest time: {} – {}",
            clock_hour(busiest),
            clock_hour(busiest + 1)
        ),
        format!("{share:.0}% of the last 7 days' data"),
        Tone::Neutral,
    ))
}

/// An hour as US English writes it, with the narrow no-break space of Unicode's locale data: `9 PM`.
pub fn clock_hour(hour: usize) -> String {
    let hour = hour % 24;
    format!(
        "{}\u{202F}{}",
        match hour % 12 {
            0 => 12,
            hour => hour,
        },
        if hour < 12 { "AM" } else { "PM" }
    )
}

fn upload_insight<Tz: TimeZone>(input: &InsightInput<Tz>) -> Option<Insight> {
    let heavy = input
        .apps_week
        .iter()
        .rev()
        .filter(|app| app.tx >= 500 << 20 && app.tx > app.rx)
        .max_by_key(|app| app.tx)?;
    Some(insight(
        "arrow.up.circle",
        format!(
            "{} uploaded {} this week",
            heavy.app,
            format_bytes(heavy.tx)
        ),
        "More than it downloaded; backup and sync apps often do this.",
        Tone::Neutral,
    ))
}

fn device_insight<Tz: TimeZone>(input: &InsightInput<Tz>) -> Option<Insight> {
    if input.new_devices == 0 {
        return None;
    }
    let noun = if input.new_devices == 1 {
        "device"
    } else {
        "devices"
    };
    Some(insight(
        "laptopcomputer.and.iphone",
        format!("{} new {noun} joined your network", input.new_devices),
        "First seen in the last 24 hours. Name them in Devices.",
        Tone::Neutral,
    ))
}
