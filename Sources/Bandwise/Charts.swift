/// Charts: live speed, usage bars by day or hour, hourly peaks, the weekly heatmap and speed-test history.
import Charts
import SwiftUI
import BandwiseCore

typealias UsagePoint = (date: Date, rx: Int64, tx: Int64)

/// Tooltip body shared by the charts' hover layer.
struct ChartTooltip: View {
    let title: String
    let rows: [(label: String, value: String, color: Color?)]

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(title).font(.caption.weight(.semibold))
            ForEach(rows, id: \.label) { row in
                HStack(spacing: 6) {
                    if let color = row.color {
                        RoundedRectangle(cornerRadius: 2).fill(color).frame(width: 8, height: 8)
                    }
                    Text(row.label).foregroundStyle(.secondary)
                    Spacer(minLength: 12)
                    Text(row.value).monospacedDigit()
                }
                .font(.caption)
            }
        }
        .padding(8)
        .frame(minWidth: 150)
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 8, style: .continuous).strokeBorder(.primary.opacity(0.1)))
    }
}

extension View {
    /// A leading value axis on the given ticks, with the scale ending at the top tick.
    func valueAxis(_ ticks: [Tick]) -> some View {
        chartYScale(domain: 0...(ticks.last?.value ?? 1))
            .chartYAxis {
                AxisMarks(position: .leading, values: ticks.map(\.value)) { value in
                    AxisGridLine(stroke: StrokeStyle(lineWidth: 0.5))
                    AxisValueLabel {
                        if let v = value.as(Double.self) {
                            Text(ticks.min { abs($0.value - v) < abs($1.value - v) }?.label ?? "")
                        }
                    }
                }
            }
    }
}

/// Stacked download/upload bars per day or per hour, with a hover tooltip.
struct UsageBars: View {
    @Environment(\.colorScheme) private var scheme
    @StateObject private var selection = Box<Date?>(nil)
    let points: [UsagePoint]
    let unit: Calendar.Component
    var height: CGFloat = 220

    var body: some View {
        Chart {
            ForEach(points, id: \.date) { point in
                BarMark(x: .value("Time", point.date, unit: unit), y: .value("Bytes", Double(point.rx)))
                    .foregroundStyle(by: .value("Direction", "Download"))
                BarMark(x: .value("Time", point.date, unit: unit), y: .value("Bytes", Double(point.tx)))
                    .foregroundStyle(by: .value("Direction", "Upload"))
            }
            if let point = selected {
                RuleMark(x: .value("Time", point.date, unit: unit))
                    .foregroundStyle(.primary.opacity(0.12))
                    .lineStyle(StrokeStyle(lineWidth: unit == .day ? 14 : 18))
                    .annotation(position: .top, spacing: 4,
                                overflowResolution: .init(x: .fit(to: .chart), y: .disabled)) {
                        ChartTooltip(title: title(point.date), rows: [
                            ("Download", formatBytes(point.rx), Palette.download(scheme)),
                            ("Upload", formatBytes(point.tx), Palette.upload(scheme)),
                            ("Total", formatBytes(point.rx + point.tx), nil),
                        ])
                    }
            }
        }
        .chartForegroundStyleScale(["Download": Palette.download(scheme), "Upload": Palette.upload(scheme)])
        .chartLegend(.hidden)
        .valueAxis(axisTicks(maxValue: Double(points.map { $0.rx + $0.tx }.max() ?? 0)))
        .chartXAxis {
            if unit == .day {
                AxisMarks(values: .stride(by: .day, count: max(1, points.count / 6))) {
                    AxisValueLabel(format: .dateTime.day().month(.abbreviated))
                }
            } else {
                AxisMarks(values: .stride(by: .hour, count: 3)) {
                    AxisValueLabel(format: .dateTime.hour())
                }
            }
        }
        .chartXSelection(value: $selection.value)
        .frame(height: height)
    }

    private var selected: UsagePoint? {
        guard let date = selection.value else { return nil }
        return points.first { Calendar.current.isDate($0.date, equalTo: date, toGranularity: unit) }
    }

    private func title(_ date: Date) -> String {
        unit == .day
            ? date.formatted(.dateTime.weekday(.abbreviated).day().month(.abbreviated))
            : date.formatted(.dateTime.hour()) + " – " + date.addingTimeInterval(3600).formatted(.dateTime.hour())
    }
}

/// Download and upload speed over the last few minutes; `compact` drops the axes for the menu popover.
struct LiveChart: View {
    @Environment(\.colorScheme) private var scheme
    @StateObject private var selection = Box<Date?>(nil)
    private let rate = RateText()
    let samples: [SpeedSample]
    var compact = false

    var body: some View {
        let peak = Double(samples.map { max($0.down, $0.up) }.max() ?? 0)
        if compact {
            chart
                .chartYAxis(.hidden)
                .chartXAxis(.hidden)
                .chartYScale(domain: 0...max(peak, 1))
        } else {
            chart
                .valueAxis(axisTicks(maxValue: peak, bits: rate.bits, perSecond: true))
                .chartXAxis {
                    AxisMarks(values: .stride(by: .minute)) {
                        AxisValueLabel(format: .dateTime.hour().minute())
                    }
                }
        }
    }

    private var chart: some View {
        Chart {
            ForEach(samples) { sample in
                AreaMark(x: .value("Time", sample.date), y: .value("Speed", Double(sample.down)),
                         series: .value("Direction", "Download"))
                    .foregroundStyle(Palette.download(scheme).opacity(0.12))
                    .interpolationMethod(.monotone)
                LineMark(x: .value("Time", sample.date), y: .value("Speed", Double(sample.down)),
                         series: .value("Direction", "Download"))
                    .foregroundStyle(Palette.download(scheme))
                    .lineStyle(StrokeStyle(lineWidth: 2, lineCap: .round))
                    .interpolationMethod(.monotone)
                LineMark(x: .value("Time", sample.date), y: .value("Speed", Double(sample.up)),
                         series: .value("Direction", "Upload"))
                    .foregroundStyle(Palette.upload(scheme))
                    .lineStyle(StrokeStyle(lineWidth: 2, lineCap: .round))
                    .interpolationMethod(.monotone)
            }
            if !compact, let sample = selected {
                RuleMark(x: .value("Time", sample.date))
                    .foregroundStyle(.primary.opacity(0.3))
                    .annotation(position: .top, spacing: 4,
                                overflowResolution: .init(x: .fit(to: .chart), y: .disabled)) {
                        ChartTooltip(title: sample.date.formatted(date: .omitted, time: .standard), rows: [
                            ("Download", rate(sample.down), Palette.download(scheme)),
                            ("Upload", rate(sample.up), Palette.upload(scheme)),
                        ])
                    }
            }
        }
        .chartXSelection(value: $selection.value)
        .accessibilityLabel("Live speed over the last few minutes")
    }

    private var selected: SpeedSample? {
        guard let date = selection.value else { return nil }
        return samples.min { abs($0.date.timeIntervalSince(date)) < abs($1.date.timeIntervalSince(date)) }
    }
}

/// Highest download and upload rate reached in each hour of a day.
struct PeakChart: View {
    @Environment(\.colorScheme) private var scheme
    @StateObject private var selection = Box<Date?>(nil)
    private let rate = RateText()
    let points: [UsagePoint]
    let day: Date

    var body: some View {
        Chart {
            ForEach(points, id: \.date) { point in
                LineMark(x: .value("Hour", point.date, unit: .hour), y: .value("Rate", Double(point.rx)),
                         series: .value("Direction", "Download"))
                    .foregroundStyle(Palette.download(scheme))
                    .lineStyle(StrokeStyle(lineWidth: 2))
                PointMark(x: .value("Hour", point.date, unit: .hour), y: .value("Rate", Double(point.rx)))
                    .foregroundStyle(Palette.download(scheme))
                    .symbolSize(40)
                LineMark(x: .value("Hour", point.date, unit: .hour), y: .value("Rate", Double(point.tx)),
                         series: .value("Direction", "Upload"))
                    .foregroundStyle(Palette.upload(scheme))
                    .lineStyle(StrokeStyle(lineWidth: 2))
                PointMark(x: .value("Hour", point.date, unit: .hour), y: .value("Rate", Double(point.tx)))
                    .foregroundStyle(Palette.upload(scheme))
                    .symbol(.square)
                    .symbolSize(40)
            }
            if let point = selected {
                RuleMark(x: .value("Hour", point.date, unit: .hour))
                    .foregroundStyle(.primary.opacity(0.3))
                    .annotation(position: .top, spacing: 4,
                                overflowResolution: .init(x: .fit(to: .chart), y: .disabled)) {
                        ChartTooltip(title: point.date.formatted(.dateTime.hour()), rows: [
                            ("Peak download", rate(point.rx), Palette.download(scheme)),
                            ("Peak upload", rate(point.tx), Palette.upload(scheme)),
                        ])
                    }
            }
        }
        .chartXScale(domain: Calendar.current.startOfDay(for: day)...Calendar.current.startOfDay(for: day)
            .addingTimeInterval(86_400))
        .chartXAxis {
            AxisMarks(values: .stride(by: .hour, count: 3)) { AxisValueLabel(format: .dateTime.hour()) }
        }
        .valueAxis(axisTicks(maxValue: Double(points.map { max($0.rx, $0.tx) }.max() ?? 0), bits: rate.bits,
                             perSecond: true))
        .chartXSelection(value: $selection.value)
        .frame(height: 180)
    }

    private var selected: UsagePoint? {
        guard let date = selection.value else { return nil }
        return points.first { Calendar.current.isDate($0.date, equalTo: date, toGranularity: .hour) }
    }
}

/// Usage by weekday and hour; darker cells carry more data.
struct UsageHeatmap: View {
    @Environment(\.colorScheme) private var scheme
    @StateObject private var hovered = Box<HeatCell?>(nil)
    let cells: [HeatCell]

    var body: some View {
        let peak = cells.map(\.bytes).max() ?? 0
        let ramp = Palette.ramp(scheme)
        VStack(alignment: .leading, spacing: 10) {
            Chart(cells) { cell in
                RectangleMark(xStart: .value("Hour", Double(cell.hour) - 0.45),
                              xEnd: .value("Hour", Double(cell.hour) + 0.45),
                              yStart: .value("Day", row(cell.weekday) - 0.42),
                              yEnd: .value("Day", row(cell.weekday) + 0.42))
                    .foregroundStyle(color(cell.bytes, peak: peak, ramp: ramp))
                    .cornerRadius(3)
            }
            .chartXScale(domain: -0.5...23.5)
            .chartYScale(domain: -0.5...6.5)
            .chartXAxis {
                AxisMarks(values: Array(stride(from: 0.0, to: 24.0, by: 3.0))) { value in
                    AxisValueLabel {
                        if let hour = value.as(Double.self) { Text(hourLabel(Int(hour))) }
                    }
                }
            }
            .chartYAxis {
                AxisMarks(position: .leading, values: orderedWeekdays.map(row)) { value in
                    AxisValueLabel {
                        if let y = value.as(Double.self) { Text(weekdayName(weekday(atRow: y))) }
                    }
                }
            }
            .chartOverlay { proxy in
                Rectangle().fill(.clear).contentShape(Rectangle())
                    .onContinuousHover { phase in
                        guard case let .active(location) = phase,
                              let hour = proxy.value(atX: location.x, as: Double.self),
                              let y = proxy.value(atY: location.y, as: Double.self)
                        else {
                            hovered.value = nil
                            return
                        }
                        let h = Int(hour.rounded())
                        let day = weekday(atRow: y)
                        hovered.value = cells.first { $0.hour == h && $0.weekday == day }
                    }
            }
            .frame(height: 230)

            HStack(spacing: 6) {
                if let cell = hovered.value {
                    Text("\(weekdayName(cell.weekday)) \(hourLabel(cell.hour)): \(formatBytes(cell.bytes))")
                        .monospacedDigit()
                } else {
                    Text("Hover a cell for its total")
                        .foregroundStyle(.secondary)
                }
                Spacer()
                Text("Less").foregroundStyle(.secondary)
                RoundedRectangle(cornerRadius: 2).fill(Palette.empty(scheme)).frame(width: 12, height: 12)
                ForEach(ramp.indices, id: \.self) {
                    RoundedRectangle(cornerRadius: 2).fill(ramp[$0]).frame(width: 12, height: 12)
                }
                Text("More").foregroundStyle(.secondary)
            }
            .font(.caption)
        }
    }

    /// Chart row for a weekday: the locale's first weekday sits at the top.
    private func row(_ weekday: Int) -> Double {
        Double(6 - (orderedWeekdays.firstIndex(of: weekday) ?? 0))
    }

    private func weekday(atRow y: Double) -> Int {
        orderedWeekdays[min(6, max(0, 6 - Int(y.rounded())))]
    }

    private var orderedWeekdays: [Int] {
        let first = Calendar.current.firstWeekday
        return (0..<7).map { (first - 1 + $0) % 7 + 1 }
    }

    private func weekdayName(_ weekday: Int) -> String {
        Calendar.current.shortWeekdaySymbols[weekday - 1]
    }

    private func hourLabel(_ hour: Int) -> String {
        Calendar.current.date(bySettingHour: hour, minute: 0, second: 0, of: Date())!.formatted(.dateTime.hour())
    }

    private func color(_ bytes: Int64, peak: Int64, ramp: [Color]) -> Color {
        guard bytes > 0, peak > 0 else { return Palette.empty(scheme) }
        let level = Int(Double(bytes) / Double(peak) * Double(ramp.count))
        return ramp[min(ramp.count - 1, level)]
    }
}

/// Download and upload results of past speed tests.
struct SpeedHistoryChart: View {
    @Environment(\.colorScheme) private var scheme
    @StateObject private var selection = Box<Date?>(nil)
    let tests: [SpeedTest]

    var body: some View {
        Chart {
            ForEach(tests) { test in
                LineMark(x: .value("Date", test.date), y: .value("Mbps", test.downBps / 1e6),
                         series: .value("Direction", "Download"))
                    .foregroundStyle(Palette.download(scheme))
                    .lineStyle(StrokeStyle(lineWidth: 2))
                PointMark(x: .value("Date", test.date), y: .value("Mbps", test.downBps / 1e6))
                    .foregroundStyle(Palette.download(scheme))
                    .symbolSize(50)
                LineMark(x: .value("Date", test.date), y: .value("Mbps", test.upBps / 1e6),
                         series: .value("Direction", "Upload"))
                    .foregroundStyle(Palette.upload(scheme))
                    .lineStyle(StrokeStyle(lineWidth: 2))
                PointMark(x: .value("Date", test.date), y: .value("Mbps", test.upBps / 1e6))
                    .foregroundStyle(Palette.upload(scheme))
                    .symbol(.square)
                    .symbolSize(50)
            }
            if let test = selected {
                RuleMark(x: .value("Date", test.date))
                    .foregroundStyle(.primary.opacity(0.3))
                    .annotation(position: .top, spacing: 4,
                                overflowResolution: .init(x: .fit(to: .chart), y: .disabled)) {
                        ChartTooltip(title: test.date.formatted(date: .abbreviated, time: .shortened), rows: [
                            ("Download", formatBits(test.downBps), Palette.download(scheme)),
                            ("Upload", formatBits(test.upBps), Palette.upload(scheme)),
                            ("Latency", "\(Int(test.latencyMs.rounded())) ms", nil),
                        ])
                    }
            }
        }
        .chartYAxis {
            AxisMarks(position: .leading, values: .automatic(desiredCount: 4)) { value in
                AxisGridLine(stroke: StrokeStyle(lineWidth: 0.5))
                AxisValueLabel {
                    if let v = value.as(Double.self) { Text("\(Int(v)) Mbps") }
                }
            }
        }
        .chartXSelection(value: $selection.value)
        .frame(height: 220)
    }

    private var selected: SpeedTest? {
        guard let date = selection.value else { return nil }
        return tests.min { abs($0.date.timeIntervalSince(date)) < abs($1.date.timeIntervalSince(date)) }
    }
}
