//! SQLite storage: hourly per-app bytes, hourly peak speeds, devices seen on the network, speed tests
//! and per-app budgets. Times are stored as seconds since the Unix epoch.

use std::collections::HashMap;
use std::fmt;
use std::path::Path;
use std::time::Duration;

use rusqlite::{params, Connection, OpenFlags, Params, Row, Transaction, TransactionBehavior};

use crate::budgets::{AppBudget, Period};
use crate::core::{app_name, Device};
use crate::speed_test::SpeedTest;

/// The upper bound for a key range that has no end.
pub const NO_END: &str = "9999";

const SCHEMA_VERSION: i64 = 3;

/// Bytes one app received and sent over some span of time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppUsage {
    pub app: String,
    pub rx: i64,
    pub tx: i64,
}

impl AppUsage {
    /// Received plus sent bytes.
    pub fn total(&self) -> i64 {
        self.rx.saturating_add(self.tx)
    }
}

/// Bytes one app received and sent in one `yyyy-MM-dd HH` hour.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HourUsage {
    pub hour: String,
    pub app: String,
    pub rx: i64,
    pub tx: i64,
}

/// Bytes (or, for peaks, bytes per second) for one day or hour key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageTotal {
    pub key: String,
    pub rx: i64,
    pub tx: i64,
}

impl UsageTotal {
    /// Received plus sent bytes.
    pub fn total(&self) -> i64 {
        self.rx.saturating_add(self.tx)
    }
}

/// A device the store has seen on the network, with the user's label for it.
#[derive(Debug, Clone, PartialEq)]
pub struct SeenDevice {
    pub mac: String,
    pub ip: String,
    pub name: String,
    pub label: Option<String>,
    pub first_seen: f64,
    pub last_seen: f64,
}

impl SeenDevice {
    /// The user's label, else the network name, else a readable placeholder.
    pub fn display_name(&self) -> &str {
        match &self.label {
            Some(label) => label,
            None if self.name == "Unknown" => "Unknown device",
            None => &self.name,
        }
    }
}

/// Whether totals are grouped per day or per hour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grain {
    Day,
    Hour,
}

/// Why the database could not be opened or upgraded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenError {
    pub description: String,
}

impl fmt::Display for OpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.description)
    }
}

impl std::error::Error for OpenError {}

/// Writes a consistent copy of the database at `from` to the new file `to`. `from` is opened read-only
/// and `to` is never overwritten.
pub fn copy_database(from: impl AsRef<Path>, to: impl AsRef<Path>) -> Result<(), OpenError> {
    let (from, to) = (from.as_ref(), to.as_ref());
    let cannot_copy = |reason: String| OpenError {
        description: format!(
            "Cannot copy {} to {}: {reason}",
            from.display(),
            to.display()
        ),
    };
    let failed = |error: rusqlite::Error| cannot_copy(error.to_string());
    let target = to
        .to_str()
        .ok_or_else(|| cannot_copy("the path is not valid UTF-8".to_string()))?;
    let db = Connection::open_with_flags(from, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(failed)?;
    db.busy_timeout(Duration::from_secs(5)).map_err(failed)?;
    // A plain file copy would miss rows still in the write-ahead log of a database that is in use.
    db.execute("VACUUM INTO ?", [target]).map_err(failed)?;
    Ok(())
}

/// The usage database.
pub struct Store {
    db: Connection,
}

impl Store {
    /// Opens the database, creating it or upgrading its schema as needed, and merges apps that the
    /// naming rule now names differently.
    pub fn open(path: impl AsRef<Path>) -> Result<Store, OpenError> {
        let path = path.as_ref();
        let cannot_open = |error: rusqlite::Error| OpenError {
            description: format!("Cannot open {}: {error}", path.display()),
        };
        let db = Connection::open(path).map_err(cannot_open)?;
        // Readers (the user's own tools, a second Bandwise) must never make a sample's write fail.
        db.busy_timeout(Duration::from_secs(5))
            .map_err(cannot_open)?;
        db.query_row("PRAGMA journal_mode = WAL", [], |_| Ok(()))
            .map_err(cannot_open)?;
        let store = Store { db };
        store.migrate()?;
        // A failed merge rolls back and is tried again on the next open; it must not block the app.
        let _ = store.normalize_app_names();
        Ok(store)
    }

    /// Upgrades the schema one version at a time inside a single transaction; any failure rolls back.
    fn migrate(&self) -> Result<(), OpenError> {
        let version: i64 = self
            .db
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(|error| OpenError {
                description: format!("Cannot read the database version: {error}"),
            })?;
        if version >= SCHEMA_VERSION {
            return Ok(());
        }
        let upgrade_failed = |error: rusqlite::Error| OpenError {
            description: format!("Database upgrade failed: {error}"),
        };
        let mut script = String::from("BEGIN;\n");
        if version < 2 {
            let legacy: bool = self
                .db
                .query_row(
                    "SELECT COUNT(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = 'usage'",
                    [],
                    |row| row.get(0),
                )
                .map_err(upgrade_failed)?;
            script.push_str(
                "CREATE TABLE IF NOT EXISTS app_usage(
                    hour TEXT NOT NULL, app TEXT NOT NULL, rx INTEGER NOT NULL, tx INTEGER NOT NULL,
                    PRIMARY KEY(hour, app));
                CREATE TABLE IF NOT EXISTS peaks(hour TEXT PRIMARY KEY, rx INTEGER NOT NULL, tx INTEGER NOT NULL);
                CREATE TABLE IF NOT EXISTS apps(name TEXT PRIMARY KEY, path TEXT NOT NULL);
                CREATE TABLE IF NOT EXISTS devices(
                    mac TEXT PRIMARY KEY, ip TEXT NOT NULL, name TEXT NOT NULL, label TEXT,
                    first_seen REAL NOT NULL, last_seen REAL NOT NULL);
                CREATE TABLE IF NOT EXISTS speed_tests(
                    date REAL PRIMARY KEY, down_bps REAL NOT NULL, up_bps REAL NOT NULL,
                    latency_ms REAL NOT NULL, rpm REAL NOT NULL);\n",
            );
            // Version 1 kept one row per day; its bytes move to that day's midnight hour so totals stay exact.
            if legacy {
                script.push_str(
                    "INSERT INTO app_usage(hour, app, rx, tx) SELECT day || ' 00', app, rx, tx FROM usage WHERE true
                    ON CONFLICT(hour, app) DO UPDATE SET rx = rx + excluded.rx, tx = tx + excluded.tx;
                    DROP TABLE usage;\n",
                );
            }
        }
        if version < 3 {
            script.push_str(
                "CREATE TABLE IF NOT EXISTS costly_usage(
                    hour TEXT NOT NULL, app TEXT NOT NULL, rx INTEGER NOT NULL, tx INTEGER NOT NULL,
                    PRIMARY KEY(hour, app));
                CREATE TABLE IF NOT EXISTS budgets(
                    app TEXT PRIMARY KEY, period TEXT NOT NULL, limit_bytes INTEGER NOT NULL,
                    alerted TEXT NOT NULL DEFAULT '');\n",
            );
        }
        script.push_str(&format!("PRAGMA user_version = {SCHEMA_VERSION};\nCOMMIT;"));
        self.db.execute_batch(&script).map_err(|error| {
            let _ = self.db.execute_batch("ROLLBACK");
            upgrade_failed(error)
        })
    }

    /// Renames apps whose stored path now maps to a different name under `app_name`, merging their bytes,
    /// so a change to the naming rule also fixes history. All or nothing: any failure rolls back.
    fn normalize_app_names(&self) -> rusqlite::Result<()> {
        let renames: Vec<(String, String, String)> = self
            .app_paths()?
            .into_iter()
            .filter_map(|(name, path)| {
                let current = app_name(Some(&path), &name);
                (current != name).then_some((name, current, path))
            })
            .collect();
        if renames.is_empty() {
            return Ok(());
        }
        self.transaction(|| {
            for (old, new, path) in &renames {
                for table in ["app_usage", "costly_usage"] {
                    self.db.execute(
                        &format!(
                            "INSERT INTO {table}(hour, app, rx, tx) SELECT hour, ?, rx, tx FROM {table} WHERE app = ?
                             ON CONFLICT(hour, app) DO UPDATE SET rx = rx + excluded.rx, tx = tx + excluded.tx"
                        ),
                        params![new, old],
                    )?;
                    self.db.execute(&format!("DELETE FROM {table} WHERE app = ?"), params![old])?;
                }
                self.db.execute("UPDATE OR IGNORE budgets SET app = ? WHERE app = ?", params![new, old])?;
                self.db.execute("DELETE FROM budgets WHERE app = ?", params![old])?;
                self.db.execute("DELETE FROM apps WHERE name = ?", params![old])?;
                self.db.execute(
                    "INSERT INTO apps(name, path) VALUES(?, ?) ON CONFLICT(name) DO NOTHING",
                    params![new, path],
                )?;
            }
            Ok(())
        })
    }

    /// Adds `(app, rx, tx)` bytes to each app's running total for the `yyyy-MM-dd HH` hour; bytes sent
    /// over a costly connection (hotspot, cellular, Low Data Mode) are also added to the
    /// costly-connection totals.
    pub fn add_usage(
        &self,
        hour: &str,
        rows: &[(&str, i64, i64)],
        costly: bool,
    ) -> rusqlite::Result<()> {
        let tables: &[&str] = if costly {
            &["app_usage", "costly_usage"]
        } else {
            &["app_usage"]
        };
        self.transaction(|| {
            for table in tables {
                let mut insert = self.db.prepare(&format!(
                    "INSERT INTO {table}(hour, app, rx, tx) VALUES(?, ?, ?, ?)
                     ON CONFLICT(hour, app) DO UPDATE SET rx = rx + excluded.rx, tx = tx + excluded.tx"
                ))?;
                for (app, rx, tx) in rows {
                    insert.execute(params![hour, app, rx, tx])?;
                }
            }
            Ok(())
        })
    }

    /// Replaces everything recorded for hours in `[from, to)` with `rows`, and the costly-connection
    /// totals for those hours with `costly_rows`. Rows for the same hour and app add up; rows outside
    /// the range are ignored. For a source that reports totals rather than increments (a system's
    /// own usage records): reading the same hours again must not count them twice.
    pub fn replace_usage(
        &self,
        from: &str,
        to: &str,
        rows: &[HourUsage],
        costly_rows: &[HourUsage],
    ) -> rusqlite::Result<()> {
        self.transaction(|| {
            for (table, rows) in [("app_usage", rows), ("costly_usage", costly_rows)] {
                self.db.execute(
                    &format!("DELETE FROM {table} WHERE hour >= ? AND hour < ?"),
                    params![from, to],
                )?;
                let mut insert = self.db.prepare(&format!(
                    "INSERT INTO {table}(hour, app, rx, tx) VALUES(?, ?, ?, ?)
                     ON CONFLICT(hour, app) DO UPDATE SET rx = rx + excluded.rx, tx = tx + excluded.tx"
                ))?;
                for row in rows {
                    if row.hour.as_str() >= from && row.hour.as_str() < to {
                        insert.execute(params![row.hour, row.app, row.rx, row.tx])?;
                    }
                }
            }
            Ok(())
        })
    }

    /// The latest hour with any recorded usage.
    pub fn latest_usage_hour(&self) -> rusqlite::Result<Option<String>> {
        self.db
            .query_row("SELECT MAX(hour) FROM app_usage", [], |row| row.get(0))
    }

    /// Per-app totals for keys in `[from, to)`, heaviest first. Keys may be days or hours.
    pub fn usage_by_app(
        &self,
        from: &str,
        to: &str,
        costly_only: bool,
    ) -> rusqlite::Result<Vec<AppUsage>> {
        let table = if costly_only {
            "costly_usage"
        } else {
            "app_usage"
        };
        self.query(
            &format!(
                "SELECT app, SUM(rx), SUM(tx) FROM {table} WHERE hour >= ? AND hour < ?
                 GROUP BY app ORDER BY SUM(rx) + SUM(tx) DESC"
            ),
            params![from, to],
            |row| {
                Ok(AppUsage {
                    app: row.get(0)?,
                    rx: row.get(1)?,
                    tx: row.get(2)?,
                })
            },
        )
    }

    /// Totals per day or per hour for keys in `[from, to)`, oldest first; optionally for one app.
    pub fn totals(
        &self,
        grain: Grain,
        from: &str,
        to: &str,
        app: Option<&str>,
    ) -> rusqlite::Result<Vec<UsageTotal>> {
        let key = if grain == Grain::Day {
            "substr(hour, 1, 10)"
        } else {
            "hour"
        };
        self.query(
            &format!(
                "SELECT {key} AS k, SUM(rx), SUM(tx) FROM app_usage
                 WHERE hour >= ? AND hour < ? AND (? IS NULL OR app = ?)
                 GROUP BY k ORDER BY k"
            ),
            params![from, to, app, app],
            usage_total,
        )
    }

    /// Raises the hour's recorded peak download and upload rates to these values if they are higher.
    pub fn record_peak(&self, hour: &str, rx: i64, tx: i64) -> rusqlite::Result<()> {
        self.write(
            "INSERT INTO peaks(hour, rx, tx) VALUES(?, ?, ?)
             ON CONFLICT(hour) DO UPDATE SET rx = MAX(rx, excluded.rx), tx = MAX(tx, excluded.tx)",
            params![hour, rx, tx],
        )
    }

    /// Peak bytes-per-second rates per hour for keys in `[from, to)`, oldest first.
    pub fn peaks(&self, from: &str, to: &str) -> rusqlite::Result<Vec<UsageTotal>> {
        self.query(
            "SELECT hour, rx, tx FROM peaks WHERE hour >= ? AND hour < ? ORDER BY hour",
            params![from, to],
            usage_total,
        )
    }

    /// Saves a data budget for an app, replacing any earlier one; a changed budget can alert again.
    pub fn set_budget(&self, budget: &AppBudget) -> rusqlite::Result<()> {
        self.write(
            "INSERT INTO budgets(app, period, limit_bytes, alerted) VALUES(?, ?, ?, '')
             ON CONFLICT(app) DO UPDATE SET period = excluded.period, limit_bytes = excluded.limit_bytes, alerted = ''",
            params![budget.app, budget.period.as_str(), budget.limit_bytes],
        )
    }

    /// Deletes the app's budget, if it has one.
    pub fn remove_budget(&self, app: &str) -> rusqlite::Result<()> {
        self.write("DELETE FROM budgets WHERE app = ?", params![app])
    }

    /// Records that the app's budget alert was sent for this day or month key.
    pub fn mark_budget_alerted(&self, app: &str, period_key: &str) -> rusqlite::Result<()> {
        self.write(
            "UPDATE budgets SET alerted = ? WHERE app = ?",
            params![period_key, app],
        )
    }

    /// Every budget, ordered by app name; a period the store does not know counts as daily.
    pub fn budgets(&self) -> rusqlite::Result<Vec<AppBudget>> {
        self.query(
            "SELECT app, period, limit_bytes, alerted FROM budgets ORDER BY app COLLATE NOCASE",
            [],
            |row| {
                Ok(AppBudget {
                    app: row.get(0)?,
                    period: Period::parse(&row.get::<_, String>(1)?).unwrap_or(Period::Day),
                    limit_bytes: row.get(2)?,
                    alerted_for: row.get(3)?,
                })
            },
        )
    }

    /// Remembers the executable path an app was last seen running from.
    pub fn set_app_path(&self, app: &str, path: &str) -> rusqlite::Result<()> {
        self.write(
            "INSERT INTO apps(name, path) VALUES(?, ?) ON CONFLICT(name) DO UPDATE SET path = excluded.path",
            params![app, path],
        )
    }

    /// The last known executable path of each app, by app name.
    pub fn app_paths(&self) -> rusqlite::Result<HashMap<String, String>> {
        Ok(self
            .query("SELECT name, path FROM apps", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })?
            .into_iter()
            .collect())
    }

    /// Marks devices as seen at `at` (Unix seconds), keeping when each was first seen and any label
    /// the user gave it.
    pub fn record_devices(&self, devices: &[Device], at: f64) -> rusqlite::Result<()> {
        self.transaction(|| {
            let mut insert = self.db.prepare(
                "INSERT INTO devices(mac, ip, name, first_seen, last_seen) VALUES(?, ?, ?, ?, ?)
                 ON CONFLICT(mac) DO UPDATE SET ip = excluded.ip, name = excluded.name, last_seen = excluded.last_seen",
            )?;
            for device in devices {
                insert.execute(params![device.mac, device.ip, device.name, at, at])?;
            }
            Ok(())
        })
    }

    /// Sets the user's name for a device; a blank label clears it.
    pub fn set_device_label(&self, mac: &str, label: &str) -> rusqlite::Result<()> {
        let trimmed = label.trim();
        let label = (!trimmed.is_empty()).then_some(trimmed);
        self.write(
            "UPDATE devices SET label = ? WHERE mac = ?",
            params![label, mac],
        )
    }

    /// All devices ever seen, most recently seen first.
    pub fn devices(&self) -> rusqlite::Result<Vec<SeenDevice>> {
        self.query(
            "SELECT mac, ip, name, label, first_seen, last_seen FROM devices ORDER BY last_seen DESC, ip",
            [],
            |row| {
                Ok(SeenDevice {
                    mac: row.get(0)?,
                    ip: row.get(1)?,
                    name: row.get(2)?,
                    label: row.get(3)?,
                    first_seen: row.get(4)?,
                    last_seen: row.get(5)?,
                })
            },
        )
    }

    /// Saves a speed test, replacing any other with the same date.
    pub fn add_speed_test(&self, test: &SpeedTest) -> rusqlite::Result<()> {
        self.write(
            "INSERT OR REPLACE INTO speed_tests(date, down_bps, up_bps, latency_ms, rpm) VALUES(?, ?, ?, ?, ?)",
            params![test.date, test.down_bps, test.up_bps, test.latency_ms, test.rpm],
        )
    }

    /// Every speed test, newest first.
    pub fn speed_tests(&self) -> rusqlite::Result<Vec<SpeedTest>> {
        self.query(
            "SELECT date, down_bps, up_bps, latency_ms, rpm FROM speed_tests ORDER BY date DESC",
            [],
            |row| {
                Ok(SpeedTest {
                    date: row.get(0)?,
                    down_bps: row.get(1)?,
                    up_bps: row.get(2)?,
                    latency_ms: row.get(3)?,
                    rpm: row.get(4)?,
                })
            },
        )
    }

    /// Runs the body in a write transaction: committed when it succeeds, rolled back when it fails or
    /// when the commit fails, so a transaction is never left open.
    fn transaction<T>(&self, body: impl FnOnce() -> rusqlite::Result<T>) -> rusqlite::Result<T> {
        let transaction = Transaction::new_unchecked(&self.db, TransactionBehavior::Immediate)?;
        let value = body()?;
        transaction.commit()?;
        Ok(value)
    }

    fn write(&self, sql: &str, params: impl Params) -> rusqlite::Result<()> {
        self.transaction(|| self.db.execute(sql, params).map(|_| ()))
    }

    fn query<T>(
        &self,
        sql: &str,
        params: impl Params,
        map: impl FnMut(&Row<'_>) -> rusqlite::Result<T>,
    ) -> rusqlite::Result<Vec<T>> {
        let mut statement = self.db.prepare(sql)?;
        let rows = statement.query_map(params, map)?;
        rows.collect()
    }
}

fn usage_total(row: &Row<'_>) -> rusqlite::Result<UsageTotal> {
    Ok(UsageTotal {
        key: row.get(0)?,
        rx: row.get(1)?,
        tx: row.get(2)?,
    })
}
