//! Checks for the SQLite store, including the upgrades from the original daily schema and from version 2.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use bandwise_core::*;
use rusqlite::Connection;

type Check = Result<(), Box<dyn std::error::Error>>;

/// A fresh database path that deletes the database's files when dropped.
struct TempStorePath(PathBuf);

impl TempStorePath {
    fn new(check: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "bandwise-check-{}-{check}.sqlite",
            std::process::id()
        ));
        let temp = TempStorePath(path);
        temp.remove_files();
        temp
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn remove_files(&self) {
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", self.0.display()));
        }
    }
}

impl Drop for TempStorePath {
    fn drop(&mut self) {
        self.remove_files();
    }
}

fn app(name: &str, rx: i64, tx: i64) -> AppUsage {
    AppUsage {
        app: name.to_string(),
        rx,
        tx,
    }
}

fn total(key: &str, rx: i64, tx: i64) -> UsageTotal {
    UsageTotal {
        key: key.to_string(),
        rx,
        tx,
    }
}

fn device(name: &str, ip: &str, mac: &str) -> Device {
    Device {
        name: name.to_string(),
        ip: ip.to_string(),
        mac: mac.to_string(),
    }
}

#[test]
fn store_sums_hourly_usage_by_app_day_and_hour() -> Check {
    let temp = TempStorePath::new("sums");
    let store = Store::open(temp.path())?;
    store.add_usage("2026-12-01 09", &[("Chrome", 100, 10)], false)?;
    store.add_usage(
        "2026-12-04 09",
        &[("Chrome", 50, 5), ("Slack", 500, 1)],
        false,
    )?;
    store.add_usage("2026-12-04 21", &[("Chrome", 50, 5)], false)?;
    store.add_usage("2026-12-05 00", &[("Chrome", 7, 7)], false)?;

    assert_eq!(
        store.usage_by_app("2026-12-04", "2026-12-05", false)?,
        [app("Slack", 500, 1), app("Chrome", 100, 10)]
    );
    assert_eq!(
        store.usage_by_app("2026-12-01", NO_END, false)?.last(),
        Some(&app("Chrome", 207, 27))
    );
    assert_eq!(
        store.totals(Grain::Day, "2026-12-01", NO_END, None)?,
        [
            total("2026-12-01", 100, 10),
            total("2026-12-04", 600, 11),
            total("2026-12-05", 7, 7)
        ]
    );
    assert_eq!(
        store.totals(Grain::Hour, "2026-12-04", "2026-12-05", Some("Chrome"))?,
        [total("2026-12-04 09", 50, 5), total("2026-12-04 21", 50, 5)]
    );
    Ok(())
}

#[test]
fn store_upgrades_daily_rows_without_losing_bytes() -> Check {
    let temp = TempStorePath::new("daily");
    Connection::open(temp.path())?.execute_batch(
        "CREATE TABLE usage(day TEXT NOT NULL, app TEXT NOT NULL, rx INTEGER NOT NULL, tx INTEGER NOT NULL,
                            PRIMARY KEY(day, app));
         INSERT INTO usage VALUES('2026-12-04', 'Chrome', 1000, 10), ('2026-12-03', 'Slack', 5, 5);",
    )?;

    let store = Store::open(temp.path())?;
    store.add_usage("2026-12-04 10", &[("Chrome", 1, 1)], false)?;
    assert_eq!(
        store.usage_by_app("2026-12-01", NO_END, false)?,
        [app("Chrome", 1001, 11), app("Slack", 5, 5)]
    );
    let reopened = Store::open(temp.path())?;
    let totals: Vec<i64> = reopened
        .usage_by_app("2026-12-01", NO_END, false)?
        .iter()
        .map(AppUsage::total)
        .collect();
    assert_eq!(totals, [1012, 10]);
    Ok(())
}

#[test]
fn store_keeps_the_highest_peak_per_hour() -> Check {
    let temp = TempStorePath::new("peaks");
    let store = Store::open(temp.path())?;
    store.record_peak("2026-12-04 09", 100, 50)?;
    store.record_peak("2026-12-04 09", 80, 70)?;
    store.record_peak("2026-12-04 10", 5, 5)?;
    store.record_peak("2026-12-03 23", 999, 999)?;
    assert_eq!(
        store.peaks("2026-12-04", NO_END)?,
        [
            total("2026-12-04 09", 100, 70),
            total("2026-12-04 10", 5, 5)
        ]
    );
    Ok(())
}

#[test]
fn store_tracks_devices_and_labels() -> Check {
    let temp = TempStorePath::new("devices");
    let store = Store::open(temp.path())?;
    let (first, later) = (1000.0, 2000.0);
    store.record_devices(
        &[
            device("Unknown", "192.168.1.20", "aa:bb:cc:00:00:01"),
            device("router.lan", "192.168.1.1", "aa:bb:cc:00:00:02"),
        ],
        first,
    )?;
    store.record_devices(
        &[device("Unknown", "192.168.1.21", "aa:bb:cc:00:00:01")],
        later,
    )?;
    store.set_device_label("aa:bb:cc:00:00:01", "  Living room TV  ")?;

    let devices = store.devices()?;
    assert_eq!(
        devices.iter().map(|d| d.mac.as_str()).collect::<Vec<_>>(),
        ["aa:bb:cc:00:00:01", "aa:bb:cc:00:00:02"]
    );
    assert_eq!(
        devices[0],
        SeenDevice {
            mac: "aa:bb:cc:00:00:01".to_string(),
            ip: "192.168.1.21".to_string(),
            name: "Unknown".to_string(),
            label: Some("Living room TV".to_string()),
            first_seen: first,
            last_seen: later,
        }
    );
    assert_eq!(devices[0].display_name(), "Living room TV");
    assert_eq!(devices[1].display_name(), "router.lan");

    store.set_device_label("aa:bb:cc:00:00:01", " ")?;
    let cleared = store.devices()?;
    assert_eq!(cleared[0].label, None);
    assert_eq!(cleared[0].display_name(), "Unknown device");
    Ok(())
}

#[test]
fn store_keeps_speed_tests_newest_first() -> Check {
    let temp = TempStorePath::new("speed");
    let store = Store::open(temp.path())?;
    let older = SpeedTest {
        date: 1000.0,
        down_bps: 1.0,
        up_bps: 2.0,
        latency_ms: 3.0,
        rpm: 4.0,
    };
    let newer = SpeedTest {
        date: 2000.0,
        down_bps: 5.0,
        up_bps: 6.0,
        latency_ms: 7.0,
        rpm: 8.0,
    };
    store.add_speed_test(&older)?;
    store.add_speed_test(&newer)?;
    assert_eq!(store.speed_tests()?, [newer, older]);
    Ok(())
}

#[test]
fn store_remembers_the_latest_app_path() -> Check {
    let temp = TempStorePath::new("paths");
    let store = Store::open(temp.path())?;
    store.set_app_path("Google Chrome", "/Applications/Google Chrome.app")?;
    store.set_app_path("Google Chrome", "/Users/x/Applications/Google Chrome.app")?;
    store.set_app_path("apsd", "/usr/libexec/apsd")?;
    let expected: HashMap<String, String> = [
        ("Google Chrome", "/Users/x/Applications/Google Chrome.app"),
        ("apsd", "/usr/libexec/apsd"),
    ]
    .into_iter()
    .map(|(name, path)| (name.to_string(), path.to_string()))
    .collect();
    assert_eq!(store.app_paths()?, expected);
    Ok(())
}

#[test]
fn store_merges_apps_renamed_by_the_naming_rule() -> Check {
    let temp = TempStorePath::new("renames");
    let store = Store::open(temp.path())?;
    store.add_usage(
        "2026-12-04 10",
        &[("2.1.335", 500, 50), ("Slack", 5, 5)],
        false,
    )?;
    store.add_usage(
        "2026-12-04 11",
        &[("2.1.336", 100, 10), ("claude", 1, 1)],
        false,
    )?;
    store.add_usage("2026-12-04 10", &[("claude", 7, 7)], false)?;
    store.set_app_path("2.1.335", "/Users/x/.local/share/claude/versions/2.1.335")?;
    store.set_app_path("2.1.336", "/Users/x/.local/share/claude/versions/2.1.336")?;
    store.set_app_path("claude", "/Users/x/.local/share/claude/versions/2.1.336")?;

    let reopened = Store::open(temp.path())?;
    assert_eq!(
        reopened.usage_by_app("2026-12-04", NO_END, false)?,
        [app("claude", 608, 68), app("Slack", 5, 5)]
    );
    assert_eq!(
        reopened.totals(Grain::Hour, "2026-12-04", NO_END, Some("claude"))?,
        [
            total("2026-12-04 10", 507, 57),
            total("2026-12-04 11", 101, 11)
        ]
    );
    assert_eq!(
        reopened.app_paths()?.into_keys().collect::<Vec<_>>(),
        ["claude"]
    );
    Ok(())
}

#[test]
fn store_keeps_costly_usage_separately() -> Check {
    let temp = TempStorePath::new("costly");
    let store = Store::open(temp.path())?;
    store.add_usage("2026-12-04 10", &[("Chrome", 100, 10)], false)?;
    store.add_usage(
        "2026-12-04 11",
        &[("Chrome", 50, 5), ("Dropbox", 7, 70)],
        true,
    )?;
    assert_eq!(
        store.usage_by_app("2026-12-04", NO_END, false)?,
        [app("Chrome", 150, 15), app("Dropbox", 7, 70)]
    );
    assert_eq!(
        store.usage_by_app("2026-12-04", NO_END, true)?,
        [app("Dropbox", 7, 70), app("Chrome", 50, 5)]
    );
    Ok(())
}

#[test]
fn store_saves_budgets_and_when_they_alerted() -> Check {
    let temp = TempStorePath::new("budgets");
    let store = Store::open(temp.path())?;
    store.set_budget(&AppBudget::new("Dropbox", Period::Day, 2 << 30))?;
    store.set_budget(&AppBudget::new("Steam", Period::Month, 50 << 30))?;
    store.mark_budget_alerted("Dropbox", "2026-12-04")?;
    store.set_budget(&AppBudget::new("Steam", Period::Month, 40 << 30))?;
    assert_eq!(
        store.budgets()?,
        [
            AppBudget {
                alerted_for: "2026-12-04".to_string(),
                ..AppBudget::new("Dropbox", Period::Day, 2 << 30)
            },
            AppBudget::new("Steam", Period::Month, 40 << 30),
        ]
    );
    store.remove_budget("Dropbox")?;
    assert_eq!(
        store
            .budgets()?
            .iter()
            .map(|b| b.app.as_str())
            .collect::<Vec<_>>(),
        ["Steam"]
    );
    Ok(())
}

#[test]
fn store_upgrades_version_two_without_losing_rows() -> Check {
    let temp = TempStorePath::new("version-two");
    Connection::open(temp.path())?.execute_batch(
        "CREATE TABLE app_usage(hour TEXT NOT NULL, app TEXT NOT NULL, rx INTEGER NOT NULL, tx INTEGER NOT NULL,
                                PRIMARY KEY(hour, app));
         INSERT INTO app_usage VALUES('2026-12-04 09', 'Chrome', 1000, 10);
         PRAGMA user_version = 2;",
    )?;

    let store = Store::open(temp.path())?;
    assert_eq!(
        store.usage_by_app("2026-12-01", NO_END, false)?,
        [app("Chrome", 1000, 10)]
    );
    store.set_budget(&AppBudget::new("Chrome", Period::Day, 1))?;
    assert_eq!(store.budgets()?.len(), 1);
    assert!(store.usage_by_app("2026-12-01", NO_END, true)?.is_empty());
    Ok(())
}

#[test]
fn store_writes_while_another_connection_reads() -> Check {
    let temp = TempStorePath::new("concurrent");
    let store = Store::open(temp.path())?;
    store.add_usage("2026-12-04 09", &[("Chrome", 1, 1)], false)?;
    let reader = Connection::open(temp.path())?;
    reader.execute_batch("BEGIN")?;
    let _: i64 = reader.query_row("SELECT COUNT(*) FROM app_usage", [], |row| row.get(0))?;
    store.add_usage("2026-12-04 10", &[("Chrome", 5, 5)], false)?;
    reader.execute_batch("COMMIT")?;
    let independent = Store::open(temp.path())?;
    assert_eq!(
        independent.usage_by_app("2026-12-04", NO_END, false)?,
        [app("Chrome", 6, 6)]
    );
    Ok(())
}

#[test]
fn store_rolls_back_a_failed_upgrade() -> Check {
    let temp = TempStorePath::new("failed-upgrade");
    Connection::open(temp.path())?
        .execute_batch("CREATE TABLE usage(day TEXT); INSERT INTO usage VALUES('2026-12-04');")?;

    let error = Store::open(temp.path()).err().expect("the upgrade fails");
    assert!(
        error.description.starts_with("Database upgrade failed: "),
        "{error}"
    );
    let db = Connection::open(temp.path())?;
    assert_eq!(
        db.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))?,
        0
    );
    let tables: String = db.query_row(
        "SELECT group_concat(name) FROM sqlite_master WHERE type = 'table'",
        [],
        |row| row.get(0),
    )?;
    assert_eq!(tables, "usage");
    Ok(())
}

#[test]
fn copy_includes_unsaved_log_rows_and_never_overwrites() -> Check {
    let source = TempStorePath::new("copy-source");
    let target = TempStorePath::new("copy-target");
    let store = Store::open(source.path())?;
    store.add_usage("2026-12-04 10", &[("Safari", 700, 30)], false)?;

    copy_database(source.path(), target.path())?;

    let copy = Store::open(target.path())?;
    assert_eq!(
        copy.usage_by_app("2026-12-04", "2026-12-05", false)?,
        vec![app("Safari", 700, 30)]
    );
    assert!(copy_database(source.path(), target.path()).is_err());
    Ok(())
}

fn hour(hour: &str, app: &str, rx: i64, tx: i64) -> HourUsage {
    HourUsage {
        hour: hour.to_string(),
        app: app.to_string(),
        rx,
        tx,
    }
}

#[test]
fn store_replaces_hours_instead_of_adding_to_them() -> Check {
    let temp = TempStorePath::new("replace");
    let store = Store::open(temp.path())?;
    assert_eq!(store.latest_usage_hour()?, None);
    store.add_usage("2026-12-04 08", &[("Chrome", 1, 1)], true)?;
    store.add_usage("2026-12-04 10", &[("Chrome", 5, 5), ("Gone", 9, 9)], true)?;

    let rows = [
        hour("2026-12-04 10", "Chrome", 100, 10),
        hour("2026-12-04 10", "Chrome", 20, 2),
        hour("2026-12-04 11", "Maps", 7, 70),
        hour("2026-12-04 08", "Outside", 50, 50),
    ];
    let costly = [hour("2026-12-04 11", "Maps", 3, 30)];
    for _ in 0..2 {
        store.replace_usage("2026-12-04 10", NO_END, &rows, &costly)?;
        assert_eq!(
            store.usage_by_app("2026-12-04", NO_END, false)?,
            [app("Chrome", 121, 13), app("Maps", 7, 70)]
        );
        assert_eq!(
            store.usage_by_app("2026-12-04", NO_END, true)?,
            [app("Maps", 3, 30), app("Chrome", 1, 1)]
        );
    }
    assert_eq!(store.latest_usage_hour()?.as_deref(), Some("2026-12-04 11"));
    Ok(())
}
