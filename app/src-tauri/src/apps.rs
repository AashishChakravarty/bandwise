//! The Apps screen's data: every app's usage over a period, one app's detail, and the per-app data
//! budgets with the checks on what the interface sends for them.

use std::collections::HashMap;

use bandwise_core::{AppBudget, NO_END, Period, Store, date_key, format_bytes, limit_in_megabytes};
use chrono::{Datelike, Days, NaiveDate};
use serde::{Deserialize, Serialize};

use crate::charts::{self, Chart, next_day, text};
use crate::settings::{LimitUnit, MAX_LIMIT_GB};

/// The smallest budget, one megabyte.
const MIN_BUDGET_GB: f64 = 1.0 / 1024.0;
const MAX_APP_NAME: usize = 255;
const GIGABYTE: f64 = (1u64 << 30) as f64;

/// The period the Apps screen sums usage over: one that ends today, or the days the user picked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Span {
    Today,
    Week,
    ThirtyDays,
    Month,
    /// From one day to another, both included; given the wrong way round, they are swapped.
    Custom {
        from: NaiveDate,
        to: NaiveDate,
    },
}

impl Span {
    /// The first and last day of the period as of `today`.
    fn days(self, today: NaiveDate) -> (NaiveDate, NaiveDate) {
        let days_ago = |days| today.checked_sub_days(Days::new(days)).unwrap_or(today);
        match self {
            Span::Today => (today, today),
            Span::Week => (days_ago(6), today),
            Span::ThirtyDays => (days_ago(29), today),
            Span::Month => (today.with_day(1).unwrap_or(today), today),
            Span::Custom { from, to } => (from.min(to), from.max(to)),
        }
    }

    /// The day keys `[from, to)` the period covers as of `today`.
    pub fn range(self, today: NaiveDate) -> (String, String) {
        let (first, last) = self.days(today);
        (date_key(first), date_key(next_day(last)))
    }

    fn label(self) -> String {
        match self {
            Span::Today => "today".to_string(),
            Span::Week => "7 days".to_string(),
            Span::ThirtyDays => "30 days".to_string(),
            Span::Month => "this month".to_string(),
            Span::Custom { from, to } => {
                let (first, last) = (from.min(to), from.max(to));
                let end = last.format("%-d %b %Y");
                if first == last {
                    end.to_string()
                } else if first.year() == last.year() {
                    format!("{} – {end}", first.format("%-d %b"))
                } else {
                    format!("{} – {end}", first.format("%-d %b %Y"))
                }
            }
        }
    }
}

/// The column the app list is ordered by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sort {
    Name,
    Download,
    Upload,
    Total,
}

/// One app's usage over the period.
#[derive(Debug, Serialize)]
pub struct Row {
    pub app: String,
    pub rx_text: String,
    pub tx_text: String,
    pub total_text: String,
    /// The app's part of all usage in the period, from 0 to 1.
    pub share: f64,
    pub share_text: String,
    pub over_budget: bool,
}

/// The app list with its summary line.
#[derive(Debug, Serialize)]
pub struct AppList {
    pub subtitle: String,
    pub rows: Vec<Row>,
}

/// An app's budget and how much of it is used.
#[derive(Debug, Serialize)]
pub struct BudgetView {
    pub period: &'static str,
    /// The limit in `unit`, the unit it reads best in, to two decimals.
    pub limit: f64,
    pub unit: LimitUnit,
    pub progress_text: String,
    /// Used bytes over the limit, capped at 1.
    pub fraction: f64,
    pub over: bool,
}

/// One app's totals for the period, its recent history and its budget.
#[derive(Debug, Serialize)]
pub struct Detail {
    pub app: String,
    pub total_text: String,
    pub rx_text: String,
    pub tx_text: String,
    pub daily: Chart,
    pub hourly: Chart,
    pub budget: Option<BudgetView>,
}

/// A budget as the Settings screen lists it.
#[derive(Debug, Serialize)]
pub struct BudgetLine {
    pub app: String,
    pub text: String,
}

/// Each app's bytes in its budget period: today's and this month's totals by app name.
pub struct BudgetUsage {
    pub today: HashMap<String, i64>,
    pub month: HashMap<String, i64>,
}

impl BudgetUsage {
    /// Reads both periods' totals as of `today`.
    pub fn load(store: &Store, today: NaiveDate) -> Result<BudgetUsage, String> {
        let totals = |span: Span| -> Result<HashMap<String, i64>, String> {
            let (from, to) = span.range(today);
            Ok(store
                .usage_by_app(&from, &to, false)
                .map_err(text)?
                .into_iter()
                .map(|app| {
                    let total = app.total();
                    (app.app, total)
                })
                .collect())
        };
        Ok(BudgetUsage {
            today: totals(Span::Today)?,
            month: totals(Span::Month)?,
        })
    }

    fn used(&self, budget: &AppBudget) -> i64 {
        let usage = match budget.period {
            Period::Day => &self.today,
            Period::Month => &self.month,
        };
        usage.get(&budget.app).copied().unwrap_or(0)
    }
}

/// Every app with usage in the period, in the chosen order; with `costly_only`, only what costly
/// connections (Personal Hotspot, cellular, Low Data Mode) carried.
pub fn list(
    store: &Store,
    today: NaiveDate,
    span: Span,
    sort: Sort,
    costly_only: bool,
) -> Result<AppList, String> {
    let (from, to) = span.range(today);
    let mut apps = store.usage_by_app(&from, &to, costly_only).map_err(text)?;
    match sort {
        Sort::Name => apps.sort_by_key(|app| app.app.to_lowercase()),
        Sort::Download => apps.sort_by_key(|app| std::cmp::Reverse(app.rx)),
        Sort::Upload => apps.sort_by_key(|app| std::cmp::Reverse(app.tx)),
        Sort::Total => {}
    }
    let budgets = store.budgets().map_err(text)?;
    let over_budget: Vec<&str> = if budgets.is_empty() {
        Vec::new()
    } else {
        let usage = BudgetUsage::load(store, today)?;
        budgets
            .iter()
            .filter(|budget| usage.used(budget) >= budget.limit_bytes)
            .map(|budget| budget.app.as_str())
            .collect()
    };
    let total = apps
        .iter()
        .fold(0i64, |sum, app| sum.saturating_add(app.total()));
    let rows: Vec<Row> = apps
        .iter()
        .map(|app| {
            let share = if total > 0 {
                app.total() as f64 / total as f64
            } else {
                0.0
            };
            Row {
                app: app.app.clone(),
                rx_text: format_bytes(app.rx),
                tx_text: format_bytes(app.tx),
                total_text: format_bytes(app.total()),
                share,
                share_text: format!("{:.0}%", share * 100.0),
                over_budget: over_budget.contains(&app.app.as_str()),
            }
        })
        .collect();
    Ok(AppList {
        subtitle: format!(
            "{} {} used {}{} ({})",
            rows.len(),
            if rows.len() == 1 { "app" } else { "apps" },
            format_bytes(total),
            if costly_only {
                " on costly connections"
            } else {
                ""
            },
            span.label()
        ),
        rows,
    })
}

/// The Apps screen's address for one app, written as the interface's own links are: every byte of
/// the name that is not a letter, a digit or one of `-_.~` is percent-encoded.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn address(app: &str) -> String {
    let mut address = String::from("apps/");
    for byte in app.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            address.push(char::from(byte));
        } else {
            address.push_str(&format!("%{byte:02X}"));
        }
    }
    address
}

/// Refuses an app name the interface could not have got from this app.
pub fn check_app_name(app: &str) -> Result<(), String> {
    if app.is_empty() || app.len() > MAX_APP_NAME {
        return Err("Unknown app.".to_string());
    }
    Ok(())
}

/// One app's totals over the period, its last 30 days, today by hour and its budget.
pub fn detail(store: &Store, today: NaiveDate, app: &str, span: Span) -> Result<Detail, String> {
    check_app_name(app)?;
    let (from, to) = span.range(today);
    let (rx, tx) = store
        .usage_by_app(&from, &to, false)
        .map_err(text)?
        .iter()
        .find(|usage| usage.app == app)
        .map_or((0, 0), |usage| (usage.rx, usage.tx));
    let budgets = store.budgets().map_err(text)?;
    let budget = match budgets.iter().find(|budget| budget.app == app) {
        Some(budget) => {
            let used = BudgetUsage::load(store, today)?.used(budget);
            let limit_gb = budget.limit_bytes as f64 / GIGABYTE;
            let megabytes = limit_in_megabytes(limit_gb);
            Some(BudgetView {
                period: budget.period.as_str(),
                limit: (limit_gb * if megabytes { 1024.0 } else { 1.0 } * 100.0).round() / 100.0,
                unit: if megabytes {
                    LimitUnit::Mb
                } else {
                    LimitUnit::Gb
                },
                progress_text: format!(
                    "{} of {} {}",
                    format_bytes(used),
                    format_bytes(budget.limit_bytes),
                    if budget.period == Period::Day {
                        "today"
                    } else {
                        "this month"
                    }
                ),
                fraction: (used as f64 / budget.limit_bytes.max(1) as f64).min(1.0),
                over: used >= budget.limit_bytes,
            })
        }
        None => None,
    };
    Ok(Detail {
        app: app.to_string(),
        total_text: format!("{} ({})", format_bytes(rx.saturating_add(tx)), span.label()),
        rx_text: format_bytes(rx),
        tx_text: format_bytes(tx),
        daily: charts::daily(store, today, 30, Some(app))?,
        hourly: charts::hourly(store, today, Some(app))?,
        budget,
    })
}

/// Saves a budget after checking it: the app must have recorded usage, the period must be `day` or
/// `month`, and the limit must be 1 MB to 1,000,000 GB.
pub fn set_budget(store: &Store, app: &str, period: &str, limit_gb: f64) -> Result<(), String> {
    check_app_name(app)?;
    let period = Period::parse(period).ok_or("A budget is per day or per month.")?;
    if !(MIN_BUDGET_GB..=MAX_LIMIT_GB).contains(&limit_gb) {
        return Err("Enter 1 MB to 1,000,000 GB.".to_string());
    }
    let known = store
        .usage_by_app("", NO_END, false)
        .map_err(text)?
        .iter()
        .any(|usage| usage.app == app);
    if !known {
        return Err("Unknown app.".to_string());
    }
    store
        .set_budget(&AppBudget::new(app, period, (limit_gb * GIGABYTE) as i64))
        .map_err(|error| format!("Could not save the budget: {error}"))
}

/// Deletes an app's budget.
pub fn remove_budget(store: &Store, app: &str) -> Result<(), String> {
    check_app_name(app)?;
    store
        .remove_budget(app)
        .map_err(|error| format!("Could not remove the budget: {error}"))
}

/// Every budget, for the Settings screen.
pub fn budget_lines(store: &Store) -> Result<Vec<BudgetLine>, String> {
    Ok(store
        .budgets()
        .map_err(text)?
        .into_iter()
        .map(|budget| BudgetLine {
            text: format!(
                "{} per {}",
                format_bytes(budget.limit_bytes),
                budget.period.as_str()
            ),
            app: budget.app,
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::charts::tests::{TempStore, day};

    fn sample() -> TempStore {
        let temp = TempStore::new(&format!("apps-{:?}", std::thread::current().id()));
        temp.add("2026-12-04 09", "Safari", 3 << 20, 1 << 20);
        temp.add("2026-12-04 10", "mail", 1 << 20, 2 << 20);
        temp.add("2026-12-01 10", "Zoom", 1 << 20, 0);
        temp.add("2026-11-20 10", "Safari", 8 << 20, 0);
        temp.add("2026-11-01 10", "Old", 8 << 20, 0);
        temp
    }

    fn names(list: &AppList) -> Vec<&str> {
        list.rows.iter().map(|row| row.app.as_str()).collect()
    }

    #[test]
    fn periods_cover_the_right_days() {
        let today = day(2026, 12, 4);
        let range = |span: Span| span.range(today);
        assert_eq!(
            range(Span::Today),
            ("2026-12-04".into(), "2026-12-05".into())
        );
        assert_eq!(range(Span::Week).0, "2026-11-28");
        assert_eq!(range(Span::ThirtyDays).0, "2026-11-05");
        assert_eq!(range(Span::Month).0, "2026-12-01");
    }

    #[test]
    fn list_follows_the_period_and_the_sort() {
        let temp = sample();
        let today = day(2026, 12, 4);
        let list_of = |span, sort| list(&temp.store, today, span, sort, false).expect("list");

        let today_list = list_of(Span::Today, Sort::Total);
        assert_eq!(names(&today_list), ["Safari", "mail"]);
        assert_eq!(today_list.subtitle, "2 apps used 7.0 MB (today)");
        assert_eq!(today_list.rows[0].share_text, "57%");
        assert_eq!(today_list.rows[0].rx_text, "3.0 MB");

        assert_eq!(
            names(&list_of(Span::Month, Sort::Name)),
            ["mail", "Safari", "Zoom"]
        );
        assert_eq!(
            names(&list_of(Span::Today, Sort::Upload)),
            ["mail", "Safari"]
        );
        assert_eq!(
            names(&list_of(Span::ThirtyDays, Sort::Download))[0],
            "Safari"
        );
        assert_eq!(list_of(Span::ThirtyDays, Sort::Total).rows.len(), 3);
        let costly = list(&temp.store, today, Span::Today, Sort::Total, true).expect("list");
        assert_eq!(
            costly.subtitle,
            "0 apps used 0 B on costly connections (today)"
        );
        assert_eq!(
            list_of(Span::Week, Sort::Total).subtitle,
            "3 apps used 8.0 MB (7 days)"
        );
    }

    #[test]
    fn a_custom_period_covers_the_chosen_days_in_either_order() {
        let temp = sample();
        let today = day(2026, 12, 4);
        let custom = |from, to| Span::Custom { from, to };
        let november = custom(day(2026, 11, 1), day(2026, 11, 20));
        assert_eq!(
            november.range(today),
            ("2026-11-01".to_string(), "2026-11-21".to_string())
        );
        let shown = list(&temp.store, today, november, Sort::Name, false).expect("list");
        assert_eq!(names(&shown), ["Old", "Safari"]);
        assert_eq!(shown.subtitle, "2 apps used 16.0 MB (1 Nov – 20 Nov 2026)");

        let backwards = custom(day(2026, 11, 20), day(2026, 11, 1));
        assert_eq!(backwards.range(today), november.range(today));
        assert_eq!(backwards.label(), november.label());
        assert_eq!(
            custom(day(2026, 12, 1), day(2026, 12, 1)).label(),
            "1 Dec 2026"
        );
        assert_eq!(
            custom(day(2025, 12, 28), day(2026, 1, 3)).label(),
            "28 Dec 2025 – 3 Jan 2026"
        );
        let one_day = custom(day(2026, 12, 1), day(2026, 12, 1));
        let zoom = detail(&temp.store, today, "Zoom", one_day).expect("detail");
        assert_eq!(zoom.total_text, "1.0 MB (1 Dec 2026)");
    }

    #[test]
    fn an_apps_address_encodes_what_a_link_would() {
        assert_eq!(address("Safari"), "apps/Safari");
        assert_eq!(
            address("Google Chrome/x%é"),
            "apps/Google%20Chrome%2Fx%25%C3%A9"
        );
    }

    #[test]
    fn unknown_periods_and_sorts_are_refused() {
        assert!(serde_json::from_str::<Span>(r#""thirty_days""#).is_ok());
        assert!(serde_json::from_str::<Span>(r#""year""#).is_err());
        assert_eq!(
            serde_json::from_str::<Span>(r#"{"custom":{"from":"2026-11-20","to":"2026-12-01"}}"#)
                .expect("custom"),
            Span::Custom {
                from: day(2026, 11, 20),
                to: day(2026, 12, 1)
            }
        );
        assert!(
            serde_json::from_str::<Span>(r#"{"custom":{"from":"2026-02-30","to":"x"}}"#).is_err()
        );
        assert!(serde_json::from_str::<Sort>(r#""download""#).is_ok());
        assert!(serde_json::from_str::<Sort>(r#""rx; DROP TABLE""#).is_err());
    }

    #[test]
    fn budgets_are_checked_before_they_are_saved() {
        let temp = sample();
        let set = |app: &str, period: &str, gb: f64| set_budget(&temp.store, app, period, gb);
        assert!(set("Safari", "week", 1.0).is_err());
        assert!(set("Safari", "day", 0.0009).is_err());
        assert!(set("Safari", "day", 1_000_000.1).is_err());
        assert!(set("Safari", "day", f64::NAN).is_err());
        assert!(set("Safari", "day", f64::INFINITY).is_err());
        assert!(set("Nobody", "day", 1.0).is_err());
        assert!(set("", "day", 1.0).is_err());
        assert!(set(&"x".repeat(256), "day", 1.0).is_err());
        assert!(temp.store.budgets().expect("budgets").is_empty());

        set("Safari", "month", 1_000_000.0).expect("largest budget");
        set("Safari", "day", 1.0 / 1024.0).expect("smallest budget, 1 MB");
        set("Safari", "day", 0.01).expect("a budget in megabytes");
        let budgets = temp.store.budgets().expect("budgets");
        assert_eq!(budgets.len(), 1);
        assert_eq!(budgets[0].limit_bytes, 10_737_418);
        assert_eq!(
            budget_lines(&temp.store).expect("lines")[0].text,
            "10.2 MB per day"
        );

        assert!(remove_budget(&temp.store, "").is_err());
        remove_budget(&temp.store, "Safari").expect("remove");
        assert!(temp.store.budgets().expect("budgets").is_empty());
    }

    #[test]
    fn detail_shows_totals_history_and_budget_progress() {
        let temp = sample();
        let today = day(2026, 12, 4);
        let plain = detail(&temp.store, today, "Safari", Span::ThirtyDays).expect("detail");
        assert_eq!(plain.total_text, "12.0 MB (30 days)");
        assert_eq!(plain.rx_text, "11.0 MB");
        assert_eq!(plain.daily.points[29].down, 3 << 20);
        assert_eq!(plain.hourly.points[9].up, 1 << 20);
        assert!(plain.budget.is_none());
        assert!(
            !list(&temp.store, today, Span::Today, Sort::Total, false)
                .expect("list")
                .rows[0]
                .over_budget
        );

        set_budget(&temp.store, "Safari", "month", 0.01).expect("budget");
        let over = detail(&temp.store, today, "Safari", Span::Today).expect("detail");
        let budget = over.budget.expect("budget");
        assert_eq!(budget.period, "month");
        assert_eq!(budget.progress_text, "4.0 MB of 10.2 MB this month");
        assert!(!budget.over);
        assert_eq!((budget.limit, budget.unit), (10.24, LimitUnit::Mb));
        set_budget(&temp.store, "Safari", "month", 2.5).expect("budget");
        let whole = detail(&temp.store, today, "Safari", Span::Today).expect("detail");
        let budget = whole.budget.expect("budget");
        assert_eq!((budget.limit, budget.unit), (2.5, LimitUnit::Gb));
        set_budget(&temp.store, "Safari", "month", 0.01).expect("budget");

        temp.add("2026-12-02 10", "Safari", 7 << 20, 0);
        let over = detail(&temp.store, today, "Safari", Span::Today).expect("detail");
        let budget = over.budget.expect("budget");
        assert!(budget.over);
        assert_eq!(budget.fraction, 1.0);
        let rows = list(&temp.store, today, Span::Today, Sort::Total, false)
            .expect("list")
            .rows;
        assert!(rows[0].over_budget);
        assert!(!rows[1].over_budget);

        assert!(detail(&temp.store, today, "", Span::Today).is_err());
        let nobody = detail(&temp.store, today, "Nobody", Span::Today).expect("detail");
        assert_eq!(nobody.total_text, "0 B (today)");
    }
}
