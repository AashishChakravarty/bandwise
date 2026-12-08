//! Usage and budget alerts: decides which notifications are due after a sample is saved and records
//! that they were sent, so each fires once per day or month.

use bandwise_core::{
    Grain, Period, Store, alert_due, budgets_passed, date_key, format_bytes, format_limit,
};
use chrono::NaiveDate;

use crate::apps::{BudgetUsage, Span};
use crate::charts::text;
use crate::settings::Settings;

/// The notification texts due as of `today`. Marks each as sent: usage alerts in `settings` (which the
/// caller saves when it changed) and budget alerts in the store.
pub fn due(
    store: &Store,
    settings: &mut Settings,
    today: NaiveDate,
) -> Result<Vec<String>, String> {
    let day = date_key(today);
    let month: String = day.chars().take(7).collect();
    let used = |span: Span| -> Result<i64, String> {
        let (from, to) = span.range(today);
        Ok(store
            .totals(Grain::Day, &from, &to, None)
            .map_err(text)?
            .iter()
            .fold(0i64, |sum, row| sum.saturating_add(row.total())))
    };
    let mut messages = Vec::new();
    let checks = [
        (
            "Daily",
            Span::Today,
            settings.daily_limit_gb,
            &mut settings.daily_alerted,
            &day,
        ),
        (
            "Monthly",
            Span::Month,
            settings.monthly_limit_gb,
            &mut settings.monthly_alerted,
            &month,
        ),
    ];
    for (label, span, limit_gb, alerted, period_key) in checks {
        if limit_gb <= 0.0 {
            continue;
        }
        let used = used(span)?;
        if alert_due(used, limit_gb, alerted, period_key) {
            alerted.clone_from(period_key);
            messages.push(format!(
                "{label} usage on this device reached {} (limit {}).",
                format_bytes(used),
                format_limit(limit_gb)
            ));
        }
    }

    let budgets = store.budgets().map_err(text)?;
    if budgets.is_empty() {
        return Ok(messages);
    }
    let usage = BudgetUsage::load(store, today)?;
    for passed in budgets_passed(&budgets, &usage.today, &usage.month, &day) {
        store
            .mark_budget_alerted(&passed.budget.app, &passed.period_key)
            .map_err(|error| format!("Could not record a budget alert: {error}"))?;
        messages.push(format!(
            "{} used {} {}, over its {} budget.",
            passed.budget.app,
            format_bytes(passed.used),
            if passed.budget.period == Period::Day {
                "today"
            } else {
                "this month"
            },
            format_bytes(passed.budget.limit_bytes)
        ));
    }
    Ok(messages)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apps::set_budget;
    use crate::charts::tests::{TempStore, day};

    #[test]
    fn usage_alerts_fire_once_per_period() {
        let temp = TempStore::new("usage-alerts");
        temp.add("2026-12-04 09", "Safari", 3 << 30, 0);
        temp.add("2026-12-01 09", "Safari", 4 << 30, 0);
        let today = day(2026, 12, 4);
        let mut settings = Settings {
            daily_limit_gb: 2.5,
            monthly_limit_gb: 10.0,
            ..Settings::default()
        };

        let first = due(&temp.store, &mut settings, today).expect("alerts");
        assert_eq!(
            first,
            ["Daily usage on this device reached 3.0 GB (limit 2.5 GB)."]
        );
        assert_eq!(settings.daily_alerted, "2026-12-04");
        assert_eq!(settings.monthly_alerted, "");
        assert!(
            due(&temp.store, &mut settings, today)
                .expect("alerts")
                .is_empty()
        );

        temp.add("2026-12-04 10", "Mail", 3 << 30, 0);
        let second = due(&temp.store, &mut settings, today).expect("alerts");
        assert_eq!(
            second,
            ["Monthly usage on this device reached 10.0 GB (limit 10 GB)."]
        );
        assert_eq!(settings.monthly_alerted, "2026-12");

        temp.add("2026-12-05 00", "Mail", 3 << 30, 0);
        let next_day = due(&temp.store, &mut settings, day(2026, 12, 5)).expect("alerts");
        assert_eq!(next_day.len(), 1);
        assert!(next_day[0].starts_with("Daily"));

        let mut off = Settings::default();
        assert!(
            due(&temp.store, &mut off, today)
                .expect("alerts")
                .is_empty()
        );
        assert_eq!(off, Settings::default());
    }

    #[test]
    fn budget_alerts_fire_once_and_are_recorded_in_the_store() {
        let temp = TempStore::new("budget-alerts");
        temp.add("2026-12-04 09", "Safari", 20 << 20, 0);
        temp.add("2026-12-04 09", "Mail", 1 << 20, 0);
        let today = day(2026, 12, 4);
        set_budget(&temp.store, "Safari", "day", 0.01).expect("budget");
        set_budget(&temp.store, "Mail", "month", 0.01).expect("budget");
        let mut settings = Settings::default();

        let first = due(&temp.store, &mut settings, today).expect("alerts");
        assert_eq!(
            first,
            ["Safari used 20.0 MB today, over its 10.2 MB budget."]
        );
        let alerted = |app: &str| {
            let budgets = temp.store.budgets().expect("budgets");
            budgets
                .iter()
                .find(|budget| budget.app == app)
                .expect("budget")
                .alerted_for
                .clone()
        };
        assert_eq!(alerted("Safari"), "2026-12-04");
        assert_eq!(alerted("Mail"), "");
        assert!(
            due(&temp.store, &mut settings, today)
                .expect("alerts")
                .is_empty()
        );

        temp.add("2026-12-04 10", "Mail", 10 << 20, 0);
        let second = due(&temp.store, &mut settings, today).expect("alerts");
        assert_eq!(
            second,
            ["Mail used 11.0 MB this month, over its 10.2 MB budget."]
        );
        assert_eq!(alerted("Mail"), "2026-12");
    }
}
