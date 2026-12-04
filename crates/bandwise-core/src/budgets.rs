//! Per-app data budgets: a daily or monthly byte limit that triggers one alert per period.

use std::collections::HashMap;

/// How often a budget's allowance starts again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Period {
    Day,
    Month,
}

impl Period {
    /// The name the store saves the period under.
    pub fn as_str(self) -> &'static str {
        match self {
            Period::Day => "day",
            Period::Month => "month",
        }
    }

    /// The period saved under this name, if it is one.
    pub fn parse(name: &str) -> Option<Period> {
        match name {
            "day" => Some(Period::Day),
            "month" => Some(Period::Month),
            _ => None,
        }
    }
}

/// A byte limit for one app per day or per month.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppBudget {
    pub app: String,
    pub period: Period,
    pub limit_bytes: i64,
    /// The day or month key the last alert was sent for; empty when none was sent.
    pub alerted_for: String,
}

impl AppBudget {
    /// A budget that has not alerted yet.
    pub fn new(app: &str, period: Period, limit_bytes: i64) -> Self {
        AppBudget {
            app: app.to_string(),
            period,
            limit_bytes,
            alerted_for: String::new(),
        }
    }

    /// The key alerts are tracked by: the day (`yyyy-MM-dd`) or the month (`yyyy-MM`).
    pub fn period_key(&self, day: &str) -> String {
        match self.period {
            Period::Day => day.to_string(),
            Period::Month => day.chars().take(7).collect(),
        }
    }
}

/// A budget whose limit was reached, with the usage that passed it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PassedBudget {
    pub budget: AppBudget,
    pub used: i64,
    pub period_key: String,
}

/// Budgets at or over their limit that have not alerted yet in the current period.
pub fn budgets_passed(
    budgets: &[AppBudget],
    today: &HashMap<String, i64>,
    month: &HashMap<String, i64>,
    day: &str,
) -> Vec<PassedBudget> {
    budgets
        .iter()
        .filter_map(|budget| {
            let usage = if budget.period == Period::Day {
                today
            } else {
                month
            };
            let used = usage.get(&budget.app).copied().unwrap_or(0);
            let period_key = budget.period_key(day);
            (budget.limit_bytes > 0
                && used >= budget.limit_bytes
                && budget.alerted_for != period_key)
                .then(|| PassedBudget {
                    budget: budget.clone(),
                    used,
                    period_key,
                })
        })
        .collect()
}
