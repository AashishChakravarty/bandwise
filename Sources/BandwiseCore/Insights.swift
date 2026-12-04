/// Plain-language observations drawn from the usage history.
import Foundation

public struct Insight: Equatable, Identifiable {
    public enum Tone: Equatable {
        case neutral
        case good
        case warning
    }

    public let symbol: String
    public let title: String
    public let detail: String
    public let tone: Tone
    public var id: String { title }

    public init(symbol: String, title: String, detail: String, tone: Tone) {
        self.symbol = symbol
        self.title = title
        self.detail = detail
        self.tone = tone
    }
}

public struct InsightInput {
    public var now: Date
    /// Daily totals covering at least the last 15 days and the current month.
    public var daily: [UsageTotal]
    /// Hourly totals for the last 7 days.
    public var hourly: [UsageTotal]
    public var appsToday: [AppUsage]
    public var appsWeek: [AppUsage]
    public var monthlyLimitGB: Double
    /// Devices first seen in the last 24 hours.
    public var newDevices: Int

    public init(now: Date, daily: [UsageTotal], hourly: [UsageTotal], appsToday: [AppUsage], appsWeek: [AppUsage],
                monthlyLimitGB: Double, newDevices: Int) {
        self.now = now
        self.daily = daily
        self.hourly = hourly
        self.appsToday = appsToday
        self.appsWeek = appsWeek
        self.monthlyLimitGB = monthlyLimitGB
        self.newDevices = newDevices
    }
}

/// The most useful observations first: the monthly limit, then trends, then notable apps and devices.
public func makeInsights(_ input: InsightInput, calendar: Calendar = .current, locale: Locale = .current) -> [Insight] {
    let result = [
        monthInsight(input, calendar, locale),
        weekInsight(input, calendar),
        topAppInsight(input),
        busiestHourInsight(input, calendar, locale),
        uploadInsight(input),
        deviceInsight(input),
    ].compactMap { $0 }
    return result.isEmpty
        ? [Insight(symbol: "hourglass", title: "Not enough data yet",
                   detail: "Insights appear after a day or two of tracking.", tone: .neutral)]
        : result
}

private let gigabyte = Double(1 << 30)

private func sum(_ totals: [UsageTotal], from: String, to: String) -> Int64 {
    totals.filter { $0.key >= from && $0.key < to }.reduce(0) { $0 + $1.total }
}

private func dayKey(_ calendar: Calendar, _ date: Date, plus days: Int) -> String {
    dayKey(calendar.date(byAdding: .day, value: days, to: date)!, calendar: calendar)
}

private func monthInsight(_ input: InsightInput, _ calendar: Calendar, _ locale: Locale) -> Insight? {
    guard let month = calendar.dateInterval(of: .month, for: input.now),
          let daysInMonth = calendar.range(of: .day, in: .month, for: input.now)?.count
    else { return nil }
    let used = sum(input.daily, from: dayKey(month.start, calendar: calendar), to: "9999")
    let limit = input.monthlyLimitGB * gigabyte
    let limitText = "\(formatLimit(input.monthlyLimitGB)) GB"
    if limit > 0, Double(used) >= limit {
        return Insight(symbol: "exclamationmark.triangle.fill", title: "Monthly limit passed",
                       detail: "\(formatBytes(used)) used of your \(limitText) limit", tone: .warning)
    }
    let elapsedDays = input.now.timeIntervalSince(month.start) / 86_400
    // Two days of data before projecting, so one heavy first morning does not dominate the forecast.
    guard used > 0, elapsedDays >= 2 else { return nil }
    let perDay = Double(used) / elapsedDays
    let projected = perDay * Double(daysInMonth)
    if limit > 0, projected > limit {
        let crossing = month.start.addingTimeInterval(limit / perDay * 86_400)
        let formatter = DateFormatter()
        formatter.calendar = calendar
        formatter.timeZone = calendar.timeZone
        formatter.locale = locale
        formatter.setLocalizedDateFormatFromTemplate("MMMd")
        return Insight(symbol: "chart.line.uptrend.xyaxis",
                       title: "On pace to pass your \(limitText) limit around \(formatter.string(from: crossing))",
                       detail: "\(formatBytes(used)) used so far, about \(formatBytes(Int64(projected))) by month end",
                       tone: .warning)
    }
    return Insight(symbol: "calendar",
                   title: "On pace for about \(formatBytes(Int64(projected))) this month",
                   detail: "\(formatBytes(used)) used so far" + (limit > 0 ? ", of your \(limitText) limit" : ""),
                   tone: limit > 0 ? .good : .neutral)
}

private func formatLimit(_ gb: Double) -> String {
    gb == gb.rounded() ? String(format: "%.0f", gb) : String(format: "%.1f", gb)
}

private func weekInsight(_ input: InsightInput, _ calendar: Calendar) -> Insight? {
    let today = dayKey(input.now, calendar: calendar)
    let lastWeekStart = dayKey(calendar, input.now, plus: -7)
    let previousWeekStart = dayKey(calendar, input.now, plus: -14)
    let lastWeek = sum(input.daily, from: lastWeekStart, to: today)
    let previousWeek = sum(input.daily, from: previousWeekStart, to: lastWeekStart)
    guard previousWeek > 0, lastWeek > 0 else { return nil }
    let change = Double(lastWeek - previousWeek) / Double(previousWeek) * 100
    let detail = "\(formatBytes(lastWeek)) in the last 7 days, \(formatBytes(previousWeek)) the week before"
    if abs(change) < 10 {
        return Insight(symbol: "equal.circle", title: "Usage steady week on week", detail: detail, tone: .neutral)
    }
    let rising = change > 0
    return Insight(symbol: rising ? "arrow.up.right.circle" : "arrow.down.right.circle",
                   title: "Usage \(rising ? "up" : "down") \(Int(abs(change).rounded()))% week on week",
                   detail: detail, tone: rising ? (change > 25 ? .warning : .neutral) : .good)
}

private func topAppInsight(_ input: InsightInput) -> Insight? {
    let total = input.appsToday.reduce(0) { $0 + $1.total }
    guard total >= 1 << 20, let top = input.appsToday.max(by: { $0.total < $1.total }) else { return nil }
    let share = Double(top.total) / Double(total)
    guard share >= 0.3 else { return nil }
    return Insight(symbol: "app.badge", title: "\(top.app) used \(Int((share * 100).rounded()))% of today's data",
                   detail: "\(formatBytes(top.total)) of \(formatBytes(total))", tone: .neutral)
}

private func busiestHourInsight(_ input: InsightInput, _ calendar: Calendar, _ locale: Locale) -> Insight? {
    var byHour = [Int64](repeating: 0, count: 24)
    for total in input.hourly {
        guard let hour = Int(total.key.suffix(2)), (0..<24).contains(hour) else { continue }
        byHour[hour] += total.total
    }
    let all = byHour.reduce(0, +)
    guard all >= 50 << 20, let busiest = byHour.indices.max(by: { byHour[$0] < byHour[$1] }) else { return nil }
    let formatter = DateFormatter()
    formatter.calendar = calendar
    formatter.timeZone = calendar.timeZone
    formatter.locale = locale
    formatter.setLocalizedDateFormatFromTemplate("j")
    let start = calendar.date(bySettingHour: busiest, minute: 0, second: 0, of: input.now)!
    let end = start.addingTimeInterval(3600)
    let share = Int((Double(byHour[busiest]) / Double(all) * 100).rounded())
    return Insight(symbol: "clock",
                   title: "Busiest time: \(formatter.string(from: start)) – \(formatter.string(from: end))",
                   detail: "\(share)% of the last 7 days' data", tone: .neutral)
}

private func uploadInsight(_ input: InsightInput) -> Insight? {
    guard let heavy = input.appsWeek.filter({ $0.tx >= 500 << 20 && $0.tx > $0.rx }).max(by: { $0.tx < $1.tx })
    else { return nil }
    return Insight(symbol: "arrow.up.circle", title: "\(heavy.app) uploaded \(formatBytes(heavy.tx)) this week",
                   detail: "More than it downloaded; backup and sync apps often do this.", tone: .neutral)
}

private func deviceInsight(_ input: InsightInput) -> Insight? {
    guard input.newDevices > 0 else { return nil }
    let noun = input.newDevices == 1 ? "device" : "devices"
    return Insight(symbol: "laptopcomputer.and.iphone", title: "\(input.newDevices) new \(noun) joined your network",
                   detail: "First seen in the last 24 hours. Name them in Devices.", tone: .neutral)
}
