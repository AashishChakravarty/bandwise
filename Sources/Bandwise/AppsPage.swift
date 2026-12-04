/// Apps: every app's download, upload and share for a period, and a detail chart for the selected app.
import SwiftUI
import BandwiseCore

final class AppsPageState: ObservableObject {
    enum Sort: String {
        case name, download, upload, total
    }

    @Published var period = Period.week
    @Published var selected: String?
    @Published var sort = Sort.total
}

struct AppsPage: View {
    @Environment(\.colorScheme) private var scheme
    @ObservedObject var model: Model
    @StateObject private var state = AppsPageState()

    var body: some View {
        let apps = sorted(model.apps(state.period))
        let total = apps.reduce(0) { $0 + $1.total }
        let selected = apps.first { $0.app == state.selected } ?? apps.first
        Page("Apps", subtitle: "\(apps.count) apps used \(formatBytes(total)) (\(state.period.rawValue.lowercased()))") {
            Picker("Period", selection: $state.period) {
                ForEach(Period.allCases) { Text($0.rawValue).tag($0) }
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .frame(width: 380)
        } content: {
            HStack(alignment: .top, spacing: 16) {
                Card {
                    header
                    Divider()
                    if apps.isEmpty {
                        Text("No usage recorded for this period.").foregroundStyle(.secondary)
                            .frame(maxWidth: .infinity, minHeight: 120)
                    }
                    LazyVStack(spacing: 2) {
                        ForEach(apps) { app in
                            row(app, share: total > 0 ? Double(app.total) / Double(total) : 0,
                                isSelected: app.app == selected?.app)
                        }
                    }
                }
                .frame(minWidth: 0, maxWidth: .infinity)
                if let selected {
                    detail(selected).frame(width: 360)
                }
            }
        }
    }

    private func sorted(_ apps: [AppUsage]) -> [AppUsage] {
        switch state.sort {
        case .name: apps.sorted { $0.app.localizedCaseInsensitiveCompare($1.app) == .orderedAscending }
        case .download: apps.sorted { $0.rx > $1.rx }
        case .upload: apps.sorted { $0.tx > $1.tx }
        case .total: apps
        }
    }

    private var header: some View {
        HStack(spacing: 12) {
            sortButton("App", .name).frame(maxWidth: .infinity, alignment: .leading)
            sortButton("Download", .download).frame(width: 84, alignment: .trailing)
            sortButton("Upload", .upload).frame(width: 84, alignment: .trailing)
            sortButton("Total", .total).frame(width: 84, alignment: .trailing)
            Text("Share").frame(width: 110, alignment: .leading)
        }
        .font(.caption.weight(.semibold))
        .foregroundStyle(.secondary)
        .padding(.horizontal, 8)
    }

    private func sortButton(_ title: String, _ sort: AppsPageState.Sort) -> some View {
        Button {
            state.sort = sort
        } label: {
            HStack(spacing: 3) {
                Text(title)
                if state.sort == sort { Image(systemName: "chevron.down").font(.caption2) }
            }
        }
        .buttonStyle(.plain)
        .foregroundStyle(state.sort == sort ? .primary : .secondary)
        .accessibilityLabel("Sort by \(title)")
    }

    private func row(_ app: AppUsage, share: Double, isSelected: Bool) -> some View {
        HStack(spacing: 12) {
            HStack(spacing: 10) {
                AppIcon(image: model.icon(for: app.app), size: 22)
                Text(app.app).lineLimit(1)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            Text(formatBytes(app.rx)).frame(width: 84, alignment: .trailing)
            Text(formatBytes(app.tx)).frame(width: 84, alignment: .trailing)
            Text(formatBytes(app.total)).fontWeight(.medium).frame(width: 84, alignment: .trailing)
            HStack(spacing: 6) {
                ProgressBar(fraction: share, tint: Palette.download(scheme))
                Text("\(Int((share * 100).rounded()))%").font(.caption).foregroundStyle(.secondary)
                    .frame(width: 32, alignment: .trailing)
            }
            .frame(width: 110)
        }
        .monospacedDigit()
        .padding(.horizontal, 8)
        .padding(.vertical, 6)
        .background(isSelected ? Color.accentColor.opacity(0.14) : .clear, in: RoundedRectangle(cornerRadius: 6))
        .contentShape(Rectangle())
        .onTapGesture { state.selected = app.app }
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(isSelected ? [.isSelected, .isButton] : .isButton)
    }

    private func detail(_ app: AppUsage) -> some View {
        VStack(spacing: 16) {
            Card {
                HStack(spacing: 12) {
                    AppIcon(image: model.icon(for: app.app), size: 44)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(app.app).font(.title3.weight(.semibold)).lineLimit(1)
                        Text("\(formatBytes(app.total)) (\(state.period.rawValue.lowercased()))")
                            .foregroundStyle(.secondary)
                    }
                }
                SeriesLegend(downValue: formatBytes(app.rx), upValue: formatBytes(app.tx))
            }
            Card("Last 30 days") {
                UsageBars(points: model.daily(days: 30, app: app.app), unit: .day, height: 160)
            }
            Card("Today by hour") {
                UsageBars(points: model.hourly(on: Date(), app: app.app), unit: .hour, height: 140)
            }
        }
    }
}
