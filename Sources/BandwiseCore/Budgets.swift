/// Per-app data budgets: a daily or monthly byte limit that triggers one alert per period.
import Foundation

public struct AppBudget: Equatable, Identifiable {
    public enum Period: String, CaseIterable, Identifiable {
        case day
        case month

        public var id: String { rawValue }
    }

    public let app: String
    public let period: Period
    public let limitBytes: Int64
    /// The day or month key the last alert was sent for; empty when none was sent.
    public let alertedFor: String
    public var id: String { app }

    public init(app: String, period: Period, limitBytes: Int64, alertedFor: String = "") {
        self.app = app
        self.period = period
        self.limitBytes = limitBytes
        self.alertedFor = alertedFor
    }

    /// The key alerts are tracked by: the day (`yyyy-MM-dd`) or the month (`yyyy-MM`).
    public func periodKey(day: String) -> String {
        period == .day ? day : String(day.prefix(7))
    }
}

public struct PassedBudget: Equatable {
    public let budget: AppBudget
    public let used: Int64
    public let periodKey: String
}

/// Budgets at or over their limit that have not alerted yet in the current period.
public func budgetsPassed(_ budgets: [AppBudget], today: [String: Int64], month: [String: Int64],
                          day: String) -> [PassedBudget] {
    budgets.compactMap { budget in
        let used = (budget.period == .day ? today : month)[budget.app] ?? 0
        let key = budget.periodKey(day: day)
        guard budget.limitBytes > 0, used >= budget.limitBytes, budget.alertedFor != key else { return nil }
        return PassedBudget(budget: budget, used: used, periodKey: key)
    }
}
