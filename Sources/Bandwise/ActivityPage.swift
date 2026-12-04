/// Activity: one day's usage and peak speeds by hour, and the weekly pattern of when data is used.
import SwiftUI
import BandwiseCore

struct ActivityPage: View {
    @ObservedObject var model: Model
    @StateObject private var day = Box(Calendar.current.startOfDay(for: Date()))
    private let rate = RateText()

    var body: some View {
        let hourly = model.hourly(on: day.value)
        let total = hourly.reduce(0) { $0 + $1.rx + $1.tx }
        let peaks = model.peaks(on: day.value)
        Page("Activity", subtitle: "When this Mac uses the internet") {
            dayPicker
        } content: {
            Card("Usage by hour", subtitle: "\(formatBytes(total)) on \(day.value.formatted(.dateTime.weekday(.wide).day().month(.wide)))") {
                SeriesLegend()
                UsageBars(points: hourly, unit: .hour, height: 220)
            }
            Card("Peak speed by hour", subtitle: "Fastest 2-second burst in each hour") {
                SeriesLegend(downValue: peaks.map(\.rx).max().map(rate.callAsFunction),
                             upValue: peaks.map(\.tx).max().map(rate.callAsFunction))
                if peaks.isEmpty {
                    Text("No speed samples for this day.").foregroundStyle(.secondary)
                        .frame(maxWidth: .infinity, minHeight: 120)
                } else {
                    PeakChart(points: peaks, day: day.value)
                }
            }
            Card("Weekly pattern", subtitle: "Data used by day and hour over the last 4 weeks") {
                UsageHeatmap(cells: model.heatmap(weeks: 4))
            }
        }
    }

    private var dayPicker: some View {
        let calendar = Calendar.current
        let isToday = calendar.isDateInToday(day.value)
        return HStack(spacing: 8) {
            Button {
                day.value = calendar.date(byAdding: .day, value: -1, to: day.value)!
            } label: {
                Image(systemName: "chevron.left")
            }
            .accessibilityLabel("Previous day")
            Text(isToday ? "Today" : day.value.formatted(.dateTime.day().month(.abbreviated).year()))
                .monospacedDigit()
                .frame(minWidth: 110)
            Button {
                day.value = calendar.date(byAdding: .day, value: 1, to: day.value)!
            } label: {
                Image(systemName: "chevron.right")
            }
            .disabled(isToday)
            .accessibilityLabel("Next day")
            Button("Today") { day.value = calendar.startOfDay(for: Date()) }
                .disabled(isToday)
        }
    }
}
