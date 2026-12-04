//! Checks for the insight rules, run as of 2026-12-20 12:00 UTC.

use bandwise_core::*;
use chrono::{DateTime, TimeZone, Utc};

const GB: i64 = 1 << 30;
const MB: i64 = 1 << 20;

fn empty() -> InsightInput<Utc> {
    let now: DateTime<Utc> = Utc
        .with_ymd_and_hms(2026, 12, 20, 12, 0, 0)
        .single()
        .expect("valid date");
    InsightInput {
        now,
        daily: Vec::new(),
        hourly: Vec::new(),
        apps_today: Vec::new(),
        apps_week: Vec::new(),
        monthly_limit_gb: 0.0,
        new_devices: 0,
    }
}

fn december(days: std::ops::RangeInclusive<u32>, rx: i64) -> Vec<UsageTotal> {
    days.map(|day| UsageTotal {
        key: format!("2026-12-{day:02}"),
        rx,
        tx: 0,
    })
    .collect()
}

fn hour(key: &str, rx: i64) -> UsageTotal {
    UsageTotal {
        key: key.to_string(),
        rx,
        tx: 0,
    }
}

fn app(name: &str, rx: i64, tx: i64) -> AppUsage {
    AppUsage {
        app: name.to_string(),
        rx,
        tx,
    }
}

fn titled(input: InsightInput<Utc>, matches: impl Fn(&str) -> bool) -> Option<Insight> {
    make_insights(&input)
        .into_iter()
        .find(|insight| matches(&insight.title))
}

fn forecast(daily: Vec<UsageTotal>, monthly_limit_gb: f64) -> Insight {
    titled(
        InsightInput {
            daily,
            monthly_limit_gb,
            ..empty()
        },
        |title| title.starts_with("On pace"),
    )
    .expect("a forecast")
}

#[test]
fn insights_say_when_there_is_no_data() {
    let titles: Vec<String> = make_insights(&empty())
        .into_iter()
        .map(|insight| insight.title)
        .collect();
    assert_eq!(titles, ["Not enough data yet"]);
}

#[test]
fn insights_compare_completed_weeks() {
    let rising = [december(6..=12, GB), december(13..=20, 2 * GB)].concat();
    let up = titled(
        InsightInput {
            daily: rising,
            ..empty()
        },
        |title| title.starts_with("Usage up"),
    )
    .expect("up");
    assert_eq!(up.title, "Usage up 100% week on week");
    assert_eq!(
        up.detail,
        "14.0 GB in the last 7 days, 7.0 GB the week before"
    );
    assert_eq!(up.tone, Tone::Warning);

    let falling = [december(6..=12, 2 * GB), december(13..=19, GB)].concat();
    let down = titled(
        InsightInput {
            daily: falling,
            ..empty()
        },
        |title| title.starts_with("Usage down"),
    )
    .expect("down");
    assert_eq!(down.title, "Usage down 50% week on week");
    assert_eq!(down.tone, Tone::Good);
}

#[test]
fn insights_forecast_the_month() {
    let daily = december(1..=20, 2 * GB);

    let plain = forecast(daily.clone(), 0.0);
    assert_eq!(plain.title, "On pace for about 63.6 GB this month");
    assert_eq!(plain.tone, Tone::Neutral);

    let under_limit = forecast(daily.clone(), 100.0);
    assert_eq!(
        under_limit.detail,
        "40.0 GB used so far, of your 100 GB limit"
    );
    assert_eq!(under_limit.tone, Tone::Good);

    let over_limit = forecast(daily.clone(), 50.0);
    assert_eq!(
        over_limit.title,
        "On pace to pass your 50 GB limit around Dec 25"
    );
    assert_eq!(over_limit.tone, Tone::Warning);

    let passed = make_insights(&InsightInput {
        daily,
        monthly_limit_gb: 30.0,
        ..empty()
    })
    .remove(0);
    assert_eq!(passed.title, "Monthly limit passed");
    assert_eq!(passed.detail, "40.0 GB used of your 30 GB limit");
}

#[test]
fn insights_name_the_top_app_today() {
    let apps_today = vec![app("Google Chrome", 600 * MB, 0), app("Slack", 400 * MB, 0)];
    let top = titled(
        InsightInput {
            apps_today,
            ..empty()
        },
        |title| title.contains("today's data"),
    )
    .expect("top app");
    assert_eq!(top.title, "Google Chrome used 60% of today's data");
    assert_eq!(top.detail, "600 MB of 1000 MB");
}

#[test]
fn insights_find_the_busiest_hour() {
    let hourly = vec![
        hour("2026-12-18 21", 300 * MB),
        hour("2026-12-19 21", 300 * MB),
        hour("2026-12-19 09", 100 * MB),
        hour("2026-12-19 23", 0),
    ];
    let busiest = titled(InsightInput { hourly, ..empty() }, |title| {
        title.starts_with("Busiest")
    })
    .expect("busiest");
    assert_eq!(busiest.title, "Busiest time: 9\u{202F}PM – 10\u{202F}PM");
    assert_eq!(busiest.detail, "86% of the last 7 days' data");
}

#[test]
fn insights_spot_upload_heavy_apps() {
    let apps_week = vec![
        app("Dropbox", 100 * MB, 2 * GB),
        app("Chrome", 5 * GB, 100 * MB),
    ];
    assert!(titled(
        InsightInput {
            apps_week,
            ..empty()
        },
        |title| title == "Dropbox uploaded 2.0 GB this week"
    )
    .is_some());
    let apps_week = vec![app("Chrome", 5 * GB, 100 * MB)];
    assert!(titled(
        InsightInput {
            apps_week,
            ..empty()
        },
        |title| title.contains("uploaded")
    )
    .is_none());
}

#[test]
fn insights_count_new_devices() {
    let joined = |new_devices: usize, title: &str| {
        titled(
            InsightInput {
                new_devices,
                ..empty()
            },
            |candidate| candidate == title,
        )
        .is_some()
    };
    assert!(joined(1, "1 new device joined your network"));
    assert!(joined(3, "3 new devices joined your network"));
}
