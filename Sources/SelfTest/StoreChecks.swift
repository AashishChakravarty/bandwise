/// Checks for the SQLite store, including the upgrade from the original daily schema.
import Foundation
import SQLite3
import BandwiseCore

/// Runs the body with a fresh database path and deletes the file afterwards.
func withTempStorePath(_ body: (String) throws -> Void) rethrows {
    let path = NSTemporaryDirectory() + "bandwise-check-\(UUID().uuidString).sqlite"
    defer { try? FileManager.default.removeItem(atPath: path) }
    try body(path)
}

func storeSumsHourlyUsageByAppDayAndHour() throws {
    try withTempStorePath { path in
        let store = try Store(path: path)
        store.addUsage(hour: "2026-12-01 09", [("Chrome", 100, 10)])
        store.addUsage(hour: "2026-12-04 09", [("Chrome", 50, 5), ("Slack", 500, 1)])
        store.addUsage(hour: "2026-12-04 21", [("Chrome", 50, 5)])
        store.addUsage(hour: "2026-12-05 00", [("Chrome", 7, 7)])

        expect(store.usageByApp(from: "2026-12-04", to: "2026-12-05") == [
            AppUsage(app: "Slack", rx: 500, tx: 1),
            AppUsage(app: "Chrome", rx: 100, tx: 10),
        ])
        expect(store.usageByApp(from: "2026-12-01").last == AppUsage(app: "Chrome", rx: 207, tx: 27))
        expect(store.totals(by: .day, from: "2026-12-01") == [
            UsageTotal(key: "2026-12-01", rx: 100, tx: 10),
            UsageTotal(key: "2026-12-04", rx: 600, tx: 11),
            UsageTotal(key: "2026-12-05", rx: 7, tx: 7),
        ])
        expect(store.totals(by: .hour, from: "2026-12-04", to: "2026-12-05", app: "Chrome") == [
            UsageTotal(key: "2026-12-04 09", rx: 50, tx: 5),
            UsageTotal(key: "2026-12-04 21", rx: 50, tx: 5),
        ])
    }
}

func storeUpgradesDailyRowsWithoutLosingBytes() throws {
    try withTempStorePath { path in
        var db: OpaquePointer?
        sqlite3_open(path, &db)
        sqlite3_exec(db, """
            CREATE TABLE usage(day TEXT NOT NULL, app TEXT NOT NULL, rx INTEGER NOT NULL, tx INTEGER NOT NULL,
                               PRIMARY KEY(day, app));
            INSERT INTO usage VALUES('2026-12-04', 'Chrome', 1000, 10), ('2026-12-03', 'Slack', 5, 5);
            """, nil, nil, nil)
        sqlite3_close(db)

        let store = try Store(path: path)
        store.addUsage(hour: "2026-12-04 10", [("Chrome", 1, 1)])
        expect(store.usageByApp(from: "2026-12-01") == [
            AppUsage(app: "Chrome", rx: 1001, tx: 11),
            AppUsage(app: "Slack", rx: 5, tx: 5),
        ])
        let reopened = try Store(path: path)
        expect(reopened.usageByApp(from: "2026-12-01").map(\.total) == [1012, 10])
    }
}

func storeKeepsTheHighestPeakPerHour() throws {
    try withTempStorePath { path in
        let store = try Store(path: path)
        store.recordPeak(hour: "2026-12-04 09", rx: 100, tx: 50)
        store.recordPeak(hour: "2026-12-04 09", rx: 80, tx: 70)
        store.recordPeak(hour: "2026-12-04 10", rx: 5, tx: 5)
        store.recordPeak(hour: "2026-12-03 23", rx: 999, tx: 999)
        expect(store.peaks(from: "2026-12-04") == [
            UsageTotal(key: "2026-12-04 09", rx: 100, tx: 70),
            UsageTotal(key: "2026-12-04 10", rx: 5, tx: 5),
        ])
    }
}

func storeTracksDevicesAndLabels() throws {
    try withTempStorePath { path in
        let store = try Store(path: path)
        let first = Date(timeIntervalSince1970: 1000)
        let later = Date(timeIntervalSince1970: 2000)
        store.recordDevices([
            Device(name: "Unknown", ip: "192.168.1.20", mac: "aa:bb:cc:00:00:01"),
            Device(name: "router.lan", ip: "192.168.1.1", mac: "aa:bb:cc:00:00:02"),
        ], at: first)
        store.recordDevices([Device(name: "Unknown", ip: "192.168.1.21", mac: "aa:bb:cc:00:00:01")], at: later)
        store.setDeviceLabel(mac: "aa:bb:cc:00:00:01", label: "  Living room TV  ")

        let devices = store.devices()
        expect(devices.map(\.mac) == ["aa:bb:cc:00:00:01", "aa:bb:cc:00:00:02"])
        expect(devices.first == SeenDevice(mac: "aa:bb:cc:00:00:01", ip: "192.168.1.21", name: "Unknown",
                                           label: "Living room TV", firstSeen: first, lastSeen: later))
        expect(devices.first?.displayName == "Living room TV")
        expect(devices.last?.displayName == "router.lan")

        store.setDeviceLabel(mac: "aa:bb:cc:00:00:01", label: " ")
        expect(store.devices().first?.label == nil)
        expect(store.devices().first?.displayName == "Unknown device")
    }
}

func storeKeepsSpeedTestsNewestFirst() throws {
    try withTempStorePath { path in
        let store = try Store(path: path)
        let older = SpeedTest(date: Date(timeIntervalSince1970: 1000), downBps: 1, upBps: 2, latencyMs: 3, rpm: 4)
        let newer = SpeedTest(date: Date(timeIntervalSince1970: 2000), downBps: 5, upBps: 6, latencyMs: 7, rpm: 8)
        store.addSpeedTest(older)
        store.addSpeedTest(newer)
        expect(store.speedTests() == [newer, older])
    }
}

func storeRemembersTheLatestAppPath() throws {
    try withTempStorePath { path in
        let store = try Store(path: path)
        store.setAppPath(app: "Google Chrome", path: "/Applications/Google Chrome.app")
        store.setAppPath(app: "Google Chrome", path: "/Users/x/Applications/Google Chrome.app")
        store.setAppPath(app: "apsd", path: "/usr/libexec/apsd")
        expect(store.appPaths() == [
            "Google Chrome": "/Users/x/Applications/Google Chrome.app",
            "apsd": "/usr/libexec/apsd",
        ])
    }
}

func storeMergesAppsRenamedByTheNamingRule() throws {
    try withTempStorePath { path in
        let store = try Store(path: path)
        store.addUsage(hour: "2026-12-04 10", [("2.1.335", 500, 50), ("Slack", 5, 5)])
        store.addUsage(hour: "2026-12-04 11", [("2.1.336", 100, 10), ("claude", 1, 1)])
        store.addUsage(hour: "2026-12-04 10", [("claude", 7, 7)])
        store.setAppPath(app: "2.1.335", path: "/Users/x/.local/share/claude/versions/2.1.335")
        store.setAppPath(app: "2.1.336", path: "/Users/x/.local/share/claude/versions/2.1.336")
        store.setAppPath(app: "claude", path: "/Users/x/.local/share/claude/versions/2.1.336")

        let reopened = try Store(path: path)
        expect(reopened.usageByApp(from: "2026-12-04") == [
            AppUsage(app: "claude", rx: 608, tx: 68),
            AppUsage(app: "Slack", rx: 5, tx: 5),
        ])
        expect(reopened.totals(by: .hour, from: "2026-12-04", app: "claude") == [
            UsageTotal(key: "2026-12-04 10", rx: 507, tx: 57),
            UsageTotal(key: "2026-12-04 11", rx: 101, tx: 11),
        ])
        expect(reopened.appPaths().keys.sorted() == ["claude"])
    }
}

func storeKeepsCostlyUsageSeparately() throws {
    try withTempStorePath { path in
        let store = try Store(path: path)
        store.addUsage(hour: "2026-12-04 10", [("Chrome", 100, 10)])
        store.addUsage(hour: "2026-12-04 11", [("Chrome", 50, 5), ("Dropbox", 7, 70)], costly: true)
        expect(store.usageByApp(from: "2026-12-04") == [
            AppUsage(app: "Chrome", rx: 150, tx: 15),
            AppUsage(app: "Dropbox", rx: 7, tx: 70),
        ])
        expect(store.usageByApp(from: "2026-12-04", costlyOnly: true) == [
            AppUsage(app: "Dropbox", rx: 7, tx: 70),
            AppUsage(app: "Chrome", rx: 50, tx: 5),
        ])
    }
}

func storeSavesBudgetsAndWhenTheyAlerted() throws {
    try withTempStorePath { path in
        let store = try Store(path: path)
        store.setBudget(AppBudget(app: "Dropbox", period: .day, limitBytes: 2 << 30))
        store.setBudget(AppBudget(app: "Steam", period: .month, limitBytes: 50 << 30))
        store.markBudgetAlerted(app: "Dropbox", periodKey: "2026-12-04")
        store.setBudget(AppBudget(app: "Steam", period: .month, limitBytes: 40 << 30))
        expect(store.budgets() == [
            AppBudget(app: "Dropbox", period: .day, limitBytes: 2 << 30, alertedFor: "2026-12-04"),
            AppBudget(app: "Steam", period: .month, limitBytes: 40 << 30),
        ])
        store.removeBudget(app: "Dropbox")
        expect(store.budgets().map(\.app) == ["Steam"])
    }
}

func storeUpgradesVersionTwoWithoutLosingRows() throws {
    try withTempStorePath { path in
        var db: OpaquePointer?
        sqlite3_open(path, &db)
        sqlite3_exec(db, """
            CREATE TABLE app_usage(hour TEXT NOT NULL, app TEXT NOT NULL, rx INTEGER NOT NULL, tx INTEGER NOT NULL,
                                   PRIMARY KEY(hour, app));
            INSERT INTO app_usage VALUES('2026-12-04 09', 'Chrome', 1000, 10);
            PRAGMA user_version = 2;
            """, nil, nil, nil)
        sqlite3_close(db)

        let store = try Store(path: path)
        expect(store.usageByApp(from: "2026-12-01") == [AppUsage(app: "Chrome", rx: 1000, tx: 10)])
        store.setBudget(AppBudget(app: "Chrome", period: .day, limitBytes: 1))
        expect(store.budgets().count == 1)
        expect(store.usageByApp(from: "2026-12-01", costlyOnly: true).isEmpty)
    }
}

func storeWritesWhileAnotherConnectionReads() throws {
    try withTempStorePath { path in
        let store = try Store(path: path)
        store.addUsage(hour: "2026-12-04 09", [("Chrome", 1, 1)])
        var reader: OpaquePointer?
        sqlite3_open(path, &reader)
        defer { sqlite3_close(reader) }
        sqlite3_exec(reader, "BEGIN; SELECT COUNT(*) FROM app_usage;", nil, nil, nil)
        store.addUsage(hour: "2026-12-04 10", [("Chrome", 5, 5)])
        sqlite3_exec(reader, "COMMIT", nil, nil, nil)
        let independent = try Store(path: path)
        expect(independent.usageByApp(from: "2026-12-04") == [AppUsage(app: "Chrome", rx: 6, tx: 6)])
    }
}
