/// Overview: headline numbers, live speed, the last 30 days, insights and today's top apps.
import SwiftUI
import BandwiseCore

struct OverviewPage: View {
    @Environment(\.colorScheme) private var scheme
    @ObservedObject var model: Model
    @AppStorage("monthlyLimitGB") private var monthlyLimit = 0.0
    private let rate = RateText()

    var body: some View {
        Page("Overview", subtitle: "Internet use on this Mac") {
            tiles
            LiveSpeedCard(live: model.live, model: model)
            HStack(alignment: .top, spacing: 16) {
                Card("Last 30 days", subtitle: "Data used per day") {
                    SeriesLegend()
                    UsageBars(points: model.daily(days: 30), unit: .day)
                }
                .frame(minWidth: 0, maxWidth: .infinity)
                Card("Insights") {
                    InsightList(insights: model.insights())
                }
                .frame(width: 320)
            }
            Card("Top apps today") {
                AppBars(model: model, apps: Array(model.apps(.today).prefix(6)))
            }
        }
    }

    private var tiles: some View {
        let today = model.total(.today)
        let week = model.total(.week)
        let month = model.total(.month)
        let monthBytes = month.rx + month.tx
        let limitBytes = monthlyLimit * Double(1 << 30)
        let peak = model.peaks(on: Date()).max { $0.rx < $1.rx }
        return HStack(spacing: 16) {
            StatTile(title: "Today", symbol: "sun.max", value: formatBytes(today.rx + today.tx),
                     caption: "↓ \(formatBytes(today.rx))  ↑ \(formatBytes(today.tx))")
            StatTile(title: "Last 7 days", symbol: "calendar", value: formatBytes(week.rx + week.tx),
                     caption: "About \(formatBytes((week.rx + week.tx) / 7)) a day")
            StatTile(title: "This month", symbol: "chart.pie", value: formatBytes(monthBytes),
                     caption: monthlyLimit > 0
                        ? "\(Int((Double(monthBytes) / limitBytes * 100).rounded()))% of your \(Int(monthlyLimit)) GB limit"
                        : "Set a monthly limit in Settings",
                     progress: monthlyLimit > 0 ? Double(monthBytes) / limitBytes : nil)
            StatTile(title: "Peak today", symbol: "bolt", value: peak.map { rate($0.rx) } ?? "–",
                     caption: peak.map { "Download, at \($0.date.formatted(.dateTime.hour()))" } ?? "No traffic yet")
        }
    }
}

/// The only part of the overview that redraws on every speed sample.
struct LiveSpeedCard: View {
    @ObservedObject var live: Live
    let model: Model
    private let rate = RateText()

    var body: some View {
        Card("Live speed", subtitle: "Last 5 minutes") {
            SeriesLegend(downValue: rate(live.down), upValue: rate(live.up))
            HStack(alignment: .top, spacing: 20) {
                LiveChart(samples: live.history).frame(height: 170)
                ActiveApps(live: live, model: model).frame(width: 300)
            }
        }
    }
}

struct InsightList: View {
    @Environment(\.colorScheme) private var scheme
    let insights: [Insight]

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            ForEach(insights) { insight in
                HStack(alignment: .top, spacing: 10) {
                    Image(systemName: insight.tone == .warning ? "exclamationmark.triangle.fill" : insight.symbol)
                        .font(.body)
                        .foregroundStyle(color(insight.tone))
                        .frame(width: 22)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(insight.title).font(.callout.weight(.medium))
                        Text(insight.detail).font(.caption).foregroundStyle(.secondary)
                    }
                    .fixedSize(horizontal: false, vertical: true)
                }
                .accessibilityElement(children: .combine)
            }
        }
    }

    private func color(_ tone: Insight.Tone) -> Color {
        switch tone {
        case .good: Palette.good(scheme)
        case .warning: Palette.warning
        case .neutral: Palette.download(scheme)
        }
    }
}

/// Apps ranked by bytes with a proportional bar each.
struct AppBars: View {
    @Environment(\.colorScheme) private var scheme
    @ObservedObject var model: Model
    let apps: [AppUsage]

    var body: some View {
        let largest = max(1, apps.map(\.total).max() ?? 1)
        VStack(spacing: 12) {
            if apps.isEmpty {
                Text("No usage recorded yet today.").foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity, minHeight: 60)
            }
            ForEach(apps) { app in
                HStack(spacing: 12) {
                    AppIcon(image: model.icon(for: app.app), size: 24)
                    Text(app.app).lineLimit(1).frame(width: 180, alignment: .leading)
                    ProgressBar(fraction: Double(app.total) / Double(largest), tint: Palette.download(scheme))
                    Text(formatBytes(app.total)).monospacedDigit().frame(width: 80, alignment: .trailing)
                }
                .accessibilityElement(children: .combine)
            }
        }
    }
}
