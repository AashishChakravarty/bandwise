/// SQLite storage: hourly per-app bytes, hourly peak speeds, devices seen on the network and speed tests.
import Foundation
import SQLite3

public struct AppUsage: Equatable, Identifiable {
    public let app: String
    public let rx: Int64
    public let tx: Int64
    public var id: String { app }
    public var total: Int64 { rx + tx }

    public init(app: String, rx: Int64, tx: Int64) {
        self.app = app
        self.rx = rx
        self.tx = tx
    }
}

/// Bytes (or, for peaks, bytes per second) for one day or hour key.
public struct UsageTotal: Equatable, Identifiable {
    public let key: String
    public let rx: Int64
    public let tx: Int64
    public var id: String { key }
    public var total: Int64 { rx + tx }

    public init(key: String, rx: Int64, tx: Int64) {
        self.key = key
        self.rx = rx
        self.tx = tx
    }
}

public struct SeenDevice: Equatable, Identifiable {
    public let mac: String
    public let ip: String
    public let name: String
    public let label: String?
    public let firstSeen: Date
    public let lastSeen: Date
    public var id: String { mac }

    /// The user's label, else the network name, else a readable placeholder.
    public var displayName: String { label ?? (name == "Unknown" ? "Unknown device" : name) }

    public init(mac: String, ip: String, name: String, label: String?, firstSeen: Date, lastSeen: Date) {
        self.mac = mac
        self.ip = ip
        self.name = name
        self.label = label
        self.firstSeen = firstSeen
        self.lastSeen = lastSeen
    }
}

public final class Store {
    public struct OpenError: Error, CustomStringConvertible {
        public let description: String
    }

    public enum Grain {
        case day
        case hour
    }

    private var db: OpaquePointer?
    private let transient = unsafeBitCast(-1, to: sqlite3_destructor_type.self)
    private static let schemaVersion: Int64 = 3

    public init(path: String) throws {
        guard sqlite3_open(path, &db) == SQLITE_OK else {
            throw OpenError(description: "Cannot open \(path)")
        }
        // Readers (the user's own tools, a second Bandwise) must never make a sample's write fail.
        sqlite3_busy_timeout(db, 5000)
        sqlite3_exec(db, "PRAGMA journal_mode = WAL", nil, nil, nil)
        try migrate()
        normalizeAppNames()
    }

    deinit { sqlite3_close(db) }

    /// Upgrades the schema one version at a time inside a single transaction; any failure rolls back.
    private func migrate() throws {
        guard let version = query("PRAGMA user_version", [], { $0.int(0) }).first else {
            throw OpenError(description: "Cannot read the database version: \(String(cString: sqlite3_errmsg(db)))")
        }
        guard version < Store.schemaVersion else { return }
        var steps: [String] = []
        if version < 2 {
            let legacy = scalar("SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'usage'") > 0
            // Version 1 kept one row per day; its bytes move to that day's midnight hour so totals stay exact.
            steps.append("""
                CREATE TABLE IF NOT EXISTS app_usage(
                    hour TEXT NOT NULL, app TEXT NOT NULL, rx INTEGER NOT NULL, tx INTEGER NOT NULL,
                    PRIMARY KEY(hour, app));
                CREATE TABLE IF NOT EXISTS peaks(hour TEXT PRIMARY KEY, rx INTEGER NOT NULL, tx INTEGER NOT NULL);
                CREATE TABLE IF NOT EXISTS apps(name TEXT PRIMARY KEY, path TEXT NOT NULL);
                CREATE TABLE IF NOT EXISTS devices(
                    mac TEXT PRIMARY KEY, ip TEXT NOT NULL, name TEXT NOT NULL, label TEXT,
                    first_seen REAL NOT NULL, last_seen REAL NOT NULL);
                CREATE TABLE IF NOT EXISTS speed_tests(
                    date REAL PRIMARY KEY, down_bps REAL NOT NULL, up_bps REAL NOT NULL,
                    latency_ms REAL NOT NULL, rpm REAL NOT NULL);
                \(legacy ? """
                    INSERT INTO app_usage(hour, app, rx, tx) SELECT day || ' 00', app, rx, tx FROM usage WHERE true
                    ON CONFLICT(hour, app) DO UPDATE SET rx = rx + excluded.rx, tx = tx + excluded.tx;
                    DROP TABLE usage;
                    """ : "")
                """)
        }
        if version < 3 {
            steps.append("""
                CREATE TABLE IF NOT EXISTS costly_usage(
                    hour TEXT NOT NULL, app TEXT NOT NULL, rx INTEGER NOT NULL, tx INTEGER NOT NULL,
                    PRIMARY KEY(hour, app));
                CREATE TABLE IF NOT EXISTS budgets(
                    app TEXT PRIMARY KEY, period TEXT NOT NULL, limit_bytes INTEGER NOT NULL,
                    alerted TEXT NOT NULL DEFAULT '');
                """)
        }
        let script = "BEGIN;\n" + steps.joined(separator: "\n")
            + "\nPRAGMA user_version = \(Store.schemaVersion);\nCOMMIT;"
        guard sqlite3_exec(db, script, nil, nil, nil) == SQLITE_OK else {
            let message = String(cString: sqlite3_errmsg(db))
            sqlite3_exec(db, "ROLLBACK", nil, nil, nil)
            throw OpenError(description: "Database upgrade failed: \(message)")
        }
    }

    /// Renames apps whose stored path now maps to a different name under `appName`, merging their bytes,
    /// so a change to the naming rule also fixes history. All or nothing: any failure rolls back.
    private func normalizeAppNames() {
        let renames = appPaths().compactMap { name, path -> (old: String, new: String, path: String)? in
            let current = appName(path: path, fallback: name)
            return current == name ? nil : (name, current, path)
        }
        guard !renames.isEmpty else { return }
        transaction {
            renames.allSatisfy { rename in
                ["app_usage", "costly_usage"].allSatisfy { table in
                    run("""
                        INSERT INTO \(table)(hour, app, rx, tx) SELECT hour, ?, rx, tx FROM \(table) WHERE app = ?
                        ON CONFLICT(hour, app) DO UPDATE SET rx = rx + excluded.rx, tx = tx + excluded.tx
                        """, [rename.new, rename.old])
                        && run("DELETE FROM \(table) WHERE app = ?", [rename.old])
                }
                    && run("UPDATE OR IGNORE budgets SET app = ? WHERE app = ?", [rename.new, rename.old])
                    && run("DELETE FROM budgets WHERE app = ?", [rename.old])
                    && run("DELETE FROM apps WHERE name = ?", [rename.old])
                    && run("INSERT INTO apps(name, path) VALUES(?, ?) ON CONFLICT(name) DO NOTHING",
                           [rename.new, rename.path])
            }
        }
    }

    /// Adds bytes to each app's running total for the `yyyy-MM-dd HH` hour; bytes sent over a costly
    /// connection (hotspot, cellular, Low Data Mode) are also added to the costly-connection totals.
    @discardableResult
    public func addUsage(hour: String, _ rows: [(app: String, rx: Int64, tx: Int64)], costly: Bool = false) -> Bool {
        transaction {
            (costly ? ["app_usage", "costly_usage"] : ["app_usage"]).allSatisfy { table in
                rows.allSatisfy { row in
                    run("""
                        INSERT INTO \(table)(hour, app, rx, tx) VALUES(?, ?, ?, ?)
                        ON CONFLICT(hour, app) DO UPDATE SET rx = rx + excluded.rx, tx = tx + excluded.tx
                        """, [hour, row.app, row.rx, row.tx])
                }
            }
        }
    }

    /// Per-app totals for keys in `[from, to)`, heaviest first. Keys may be days or hours.
    public func usageByApp(from: String, to: String = "9999", costlyOnly: Bool = false) -> [AppUsage] {
        query("""
            SELECT app, SUM(rx), SUM(tx) FROM \(costlyOnly ? "costly_usage" : "app_usage") WHERE hour >= ? AND hour < ?
            GROUP BY app ORDER BY SUM(rx) + SUM(tx) DESC
            """, [from, to]) { AppUsage(app: $0.text(0), rx: $0.int(1), tx: $0.int(2)) }
    }

    /// Totals per day or per hour for keys in `[from, to)`, oldest first; optionally for one app.
    public func totals(by grain: Grain, from: String, to: String = "9999", app: String? = nil) -> [UsageTotal] {
        let key = grain == .day ? "substr(hour, 1, 10)" : "hour"
        return query("""
            SELECT \(key) AS k, SUM(rx), SUM(tx) FROM app_usage
            WHERE hour >= ? AND hour < ? AND (? IS NULL OR app = ?)
            GROUP BY k ORDER BY k
            """, [from, to, app, app]) { UsageTotal(key: $0.text(0), rx: $0.int(1), tx: $0.int(2)) }
    }

    /// Raises the hour's recorded peak download and upload rates to these values if they are higher.
    public func recordPeak(hour: String, rx: Int64, tx: Int64) {
        run("""
            INSERT INTO peaks(hour, rx, tx) VALUES(?, ?, ?)
            ON CONFLICT(hour) DO UPDATE SET rx = MAX(rx, excluded.rx), tx = MAX(tx, excluded.tx)
            """, [hour, rx, tx])
    }

    /// Peak bytes-per-second rates per hour from the given key onwards, oldest first.
    public func peaks(from: String, to: String = "9999") -> [UsageTotal] {
        query("SELECT hour, rx, tx FROM peaks WHERE hour >= ? AND hour < ? ORDER BY hour", [from, to]) {
            UsageTotal(key: $0.text(0), rx: $0.int(1), tx: $0.int(2))
        }
    }

    /// Saves a data budget for an app, replacing any earlier one; a changed budget can alert again.
    public func setBudget(_ budget: AppBudget) {
        run("""
            INSERT INTO budgets(app, period, limit_bytes, alerted) VALUES(?, ?, ?, '')
            ON CONFLICT(app) DO UPDATE SET period = excluded.period, limit_bytes = excluded.limit_bytes, alerted = ''
            """, [budget.app, budget.period.rawValue, budget.limitBytes])
    }

    public func removeBudget(app: String) {
        run("DELETE FROM budgets WHERE app = ?", [app])
    }

    /// Records that the app's budget alert was sent for this day or month key.
    public func markBudgetAlerted(app: String, periodKey: String) {
        run("UPDATE budgets SET alerted = ? WHERE app = ?", [periodKey, app])
    }

    public func budgets() -> [AppBudget] {
        query("SELECT app, period, limit_bytes, alerted FROM budgets ORDER BY app COLLATE NOCASE", []) {
            AppBudget(app: $0.text(0), period: AppBudget.Period(rawValue: $0.text(1)) ?? .day,
                      limitBytes: $0.int(2), alertedFor: $0.text(3))
        }
    }

    public func setAppPath(app: String, path: String) {
        run("INSERT INTO apps(name, path) VALUES(?, ?) ON CONFLICT(name) DO UPDATE SET path = excluded.path",
            [app, path])
    }

    public func appPaths() -> [String: String] {
        Dictionary(query("SELECT name, path FROM apps", []) { ($0.text(0), $0.text(1)) },
                   uniquingKeysWith: { $1 })
    }

    /// Marks devices as seen now, keeping when each was first seen and any label the user gave it.
    public func recordDevices(_ devices: [Device], at date: Date) {
        transaction {
            devices.allSatisfy { device in
                run("""
                    INSERT INTO devices(mac, ip, name, first_seen, last_seen) VALUES(?, ?, ?, ?, ?)
                    ON CONFLICT(mac) DO UPDATE SET ip = excluded.ip, name = excluded.name, last_seen = excluded.last_seen
                    """, [device.mac, device.ip, device.name, date.timeIntervalSince1970, date.timeIntervalSince1970])
            }
        }
    }

    /// Sets the user's name for a device; a blank label clears it.
    public func setDeviceLabel(mac: String, label: String) {
        let trimmed = label.trimmingCharacters(in: .whitespacesAndNewlines)
        run("UPDATE devices SET label = ? WHERE mac = ?", [trimmed.isEmpty ? nil : trimmed, mac])
    }

    /// All devices ever seen, most recently seen first.
    public func devices() -> [SeenDevice] {
        query("SELECT mac, ip, name, label, first_seen, last_seen FROM devices ORDER BY last_seen DESC, ip", []) {
            SeenDevice(mac: $0.text(0), ip: $0.text(1), name: $0.text(2), label: $0.optionalText(3),
                       firstSeen: Date(timeIntervalSince1970: $0.double(4)),
                       lastSeen: Date(timeIntervalSince1970: $0.double(5)))
        }
    }

    public func addSpeedTest(_ test: SpeedTest) {
        run("INSERT OR REPLACE INTO speed_tests(date, down_bps, up_bps, latency_ms, rpm) VALUES(?, ?, ?, ?, ?)",
            [test.date.timeIntervalSince1970, test.downBps, test.upBps, test.latencyMs, test.rpm])
    }

    /// Every speed test, newest first.
    public func speedTests() -> [SpeedTest] {
        query("SELECT date, down_bps, up_bps, latency_ms, rpm FROM speed_tests ORDER BY date DESC", []) {
            SpeedTest(date: Date(timeIntervalSince1970: $0.double(0)), downBps: $0.double(1), upBps: $0.double(2),
                      latencyMs: $0.double(3), rpm: $0.double(4))
        }
    }

    // MARK: - SQLite plumbing

    /// Runs the body in a write transaction: committed when it returns true, rolled back otherwise or
    /// when the commit fails, so a transaction is never left open.
    @discardableResult
    private func transaction(_ body: () -> Bool) -> Bool {
        guard sqlite3_exec(db, "BEGIN IMMEDIATE", nil, nil, nil) == SQLITE_OK else { return false }
        if body(), sqlite3_exec(db, "COMMIT", nil, nil, nil) == SQLITE_OK { return true }
        sqlite3_exec(db, "ROLLBACK", nil, nil, nil)
        return false
    }

    private func scalar(_ sql: String) -> Int64 {
        query(sql, []) { $0.int(0) }.first ?? 0
    }

    @discardableResult
    private func run(_ sql: String, _ params: [Any?]) -> Bool {
        guard let stmt = prepare(sql, params) else { return false }
        defer { sqlite3_finalize(stmt) }
        return sqlite3_step(stmt) == SQLITE_DONE
    }

    private func query<T>(_ sql: String, _ params: [Any?], _ row: (Row) -> T) -> [T] {
        guard let stmt = prepare(sql, params) else { return [] }
        defer { sqlite3_finalize(stmt) }
        var result: [T] = []
        while sqlite3_step(stmt) == SQLITE_ROW {
            result.append(row(Row(stmt: stmt)))
        }
        return result
    }

    private func prepare(_ sql: String, _ params: [Any?]) -> OpaquePointer? {
        var stmt: OpaquePointer?
        guard sqlite3_prepare_v2(db, sql, -1, &stmt, nil) == SQLITE_OK else { return nil }
        for (offset, value) in params.enumerated() {
            let index = Int32(offset + 1)
            switch value {
            case let v as String: sqlite3_bind_text(stmt, index, v, -1, transient)
            case let v as Int64: sqlite3_bind_int64(stmt, index, v)
            case let v as Double: sqlite3_bind_double(stmt, index, v)
            default: sqlite3_bind_null(stmt, index)
            }
        }
        return stmt
    }

    private struct Row {
        let stmt: OpaquePointer?

        func text(_ column: Int32) -> String { optionalText(column) ?? "" }
        func optionalText(_ column: Int32) -> String? {
            sqlite3_column_text(stmt, column).map { String(cString: $0) }
        }
        func int(_ column: Int32) -> Int64 { sqlite3_column_int64(stmt, column) }
        func double(_ column: Int32) -> Double { sqlite3_column_double(stmt, column) }
    }
}
