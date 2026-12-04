/// Checks for the insight rules, run against a fixed UTC calendar and US English text.
import Foundation
import BandwiseCore

private let gb: Int64 = 1 << 30
private let mb: Int64 = 1 << 20
private let english = Locale(identifier: "en_US")

private var utc: Calendar {
    var calendar = Calendar(identifier: .gregorian)
    calendar.timeZone = TimeZone(identifier: "UTC")!
    return calendar
}

private func december(_ day: Int) -> String {
    String(format: "2026-12-%02d", day)
}

/// Builds insights as of 2026-12-20 12:00 UTC.
private func insights(daily: [UsageTotal] = [], hourly: [UsageTotal] = [], appsToday: [AppUsage] = [],
                      appsWeek: [AppUsage] = [], limitGB: Double = 0, newDevices: Int = 0) -> [Insight] {
    let now = utc.date(from: DateComponents(year: 2026, month: 12, day: 20, hour: 12))!
    let input = InsightInput(now: now, daily: daily, hourly: hourly, appsToday: appsToday, appsWeek: appsWeek,
                             monthlyLimitGB: limitGB, newDevices: newDevices)
    return makeInsights(input, calendar: utc, locale: english)
}

func insightsSayWhenThereIsNoData() {
    expect(insights().map(\.title) == ["Not enough data yet"])
}

func insightsCompareCompletedWeeks() {
    let rising = (6...12).map { UsageTotal(key: december($0), rx: gb, tx: 0) }
        + (13...20).map { UsageTotal(key: december($0), rx: 2 * gb, tx: 0) }
    let up = insights(daily: rising).first { $0.title.hasPrefix("Usage up") }
    expect(up?.title == "Usage up 100% week on week")
    expect(up?.detail == "14.0 GB in the last 7 days, 7.0 GB the week before")
    expect(up?.tone == .warning)

    let falling = (6...12).map { UsageTotal(key: december($0), rx: 2 * gb, tx: 0) }
        + (13...19).map { UsageTotal(key: december($0), rx: gb, tx: 0) }
    let down = insights(daily: falling).first { $0.title.hasPrefix("Usage down") }
    expect(down?.title == "Usage down 50% week on week")
    expect(down?.tone == .good)
}

func insightsForecastTheMonth() {
    let daily = (1...20).map { UsageTotal(key: december($0), rx: 2 * gb, tx: 0) }

    let plain = insights(daily: daily).first { $0.title.hasPrefix("On pace") }
    expect(plain?.title == "On pace for about 63.6 GB this month")
    expect(plain?.tone == .neutral)

    let underLimit = insights(daily: daily, limitGB: 100).first { $0.title.hasPrefix("On pace") }
    expect(underLimit?.detail == "40.0 GB used so far, of your 100 GB limit")
    expect(underLimit?.tone == .good)

    let overLimit = insights(daily: daily, limitGB: 50).first { $0.title.hasPrefix("On pace") }
    expect(overLimit?.title == "On pace to pass your 50 GB limit around Dec 25")
    expect(overLimit?.tone == .warning)

    let passed = insights(daily: daily, limitGB: 30).first
    expect(passed?.title == "Monthly limit passed")
    expect(passed?.detail == "40.0 GB used of your 30 GB limit")
}

func insightsNameTheTopAppToday() {
    let apps = [AppUsage(app: "Google Chrome", rx: 600 * mb, tx: 0), AppUsage(app: "Slack", rx: 400 * mb, tx: 0)]
    let top = insights(appsToday: apps).first { $0.title.contains("today's data") }
    expect(top?.title == "Google Chrome used 60% of today's data")
    expect(top?.detail == "600 MB of 1000 MB")
}

func insightsFindTheBusiestHour() {
    let hourly = [
        UsageTotal(key: "2026-12-18 21", rx: 300 * mb, tx: 0),
        UsageTotal(key: "2026-12-19 21", rx: 300 * mb, tx: 0),
        UsageTotal(key: "2026-12-19 09", rx: 100 * mb, tx: 0),
        UsageTotal(key: "2026-12-19 23", rx: 0, tx: 0),
    ]
    let busiest = insights(hourly: hourly).first { $0.title.hasPrefix("Busiest") }
    expect(busiest?.title == "Busiest time: 9\u{202F}PM – 10\u{202F}PM")
    expect(busiest?.detail == "86% of the last 7 days' data")
}

func insightsSpotUploadHeavyApps() {
    let apps = [AppUsage(app: "Dropbox", rx: 100 * mb, tx: 2 * gb), AppUsage(app: "Chrome", rx: 5 * gb, tx: 100 * mb)]
    expect(insights(appsWeek: apps).contains { $0.title == "Dropbox uploaded 2.0 GB this week" })
    expect(!insights(appsWeek: [AppUsage(app: "Chrome", rx: 5 * gb, tx: 100 * mb)])
        .contains { $0.title.contains("uploaded") })
}

func insightsCountNewDevices() {
    expect(insights(newDevices: 1).contains { $0.title == "1 new device joined your network" })
    expect(insights(newDevices: 3).contains { $0.title == "3 new devices joined your network" })
}
