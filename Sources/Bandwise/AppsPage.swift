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
    @Published var costlyOnly = false
}

/// The budget being edited, reset whenever another app is selected.
final class BudgetDraft: ObservableObject {
    @Published var period: AppBudget.Period
    @Published var gigabytes: Double

    init(_ budget: AppBudget?) {
        period = budget?.period ?? .day
        gigabytes = budget.map { Double($0.limitBytes) / Double(1 << 30) } ?? 1
    }
}

struct AppsPage: View {
    @Environment(\.colorScheme) private var scheme
    @ObservedObject var model: Model
    @StateObject private var state = AppsPageState()

    var body: some View {
        let apps = sorted(model.apps(state.period, costlyOnly: state.costlyOnly))
        let total = apps.reduce(0) { $0 + $1.total }
        let selected = apps.first { $0.app == state.selected } ?? apps.first
        let budgets = Dictionary(model.budgets().map { ($0.app, $0) }, uniquingKeysWith: { $1 })
        let scope = state.costlyOnly ? " on costly connections" : ""
        Page("Apps", subtitle: "\(apps.count) apps used \(formatBytes(total))\(scope) (\(state.period.rawValue.lowercased()))") {
            HStack(spacing: 12) {
                Picker("Connections", selection: $state.costlyOnly) {
                    Text("All connections").tag(false)
                    Text("Costly only").tag(true)
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .frame(width: 230)
                .help("Costly connections are Personal Hotspot, cellular and Low Data Mode networks.")
                Picker("Period", selection: $state.period) {
                    ForEach(Period.allCases) { Text($0.rawValue).tag($0) }
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .frame(width: 380)
            }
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
                                isSelected: app.app == selected?.app,
                                overBudget: budgets[app.app].map { model.usage(of: $0) >= $0.limitBytes } ?? false)
                        }
                    }
                }
                .frame(minWidth: 0, maxWidth: .infinity)
                if let selected {
                    detail(selected, budget: budgets[selected.app]).frame(width: 360)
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

    private func row(_ app: AppUsage, share: Double, isSelected: Bool, overBudget: Bool) -> some View {
        HStack(spacing: 12) {
            HStack(spacing: 10) {
                AppIcon(image: model.icon(for: app.app), size: 22)
                VStack(alignment: .leading, spacing: 1) {
                    HStack(spacing: 4) {
                        Text(app.app).lineLimit(1)
                        if overBudget {
                            Image(systemName: "exclamationmark.triangle.fill")
                                .foregroundStyle(Palette.warning)
                                .help("Over its data budget")
                                .accessibilityLabel("Over budget")
                        }
                    }
                    AppRateLabel(live: model.live, app: app.app)
                        .font(.caption2)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                        .minimumScaleFactor(0.7)
                }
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

    private func detail(_ app: AppUsage, budget: AppBudget?) -> some View {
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
            BudgetCard(model: model, app: app.app, budget: budget).id(app.app)
            Card("Last 30 days") {
                UsageBars(points: model.daily(days: 30, app: app.app), unit: .day, height: 160)
            }
            Card("Today by hour") {
                UsageBars(points: model.hourly(on: Date(), app: app.app), unit: .hour, height: 140)
            }
        }
    }
}

/// Shows an app's progress against its data budget and lets the user set, change or remove it.
struct BudgetCard: View {
    @Environment(\.colorScheme) private var scheme
    @ObservedObject var model: Model
    let app: String
    let budget: AppBudget?
    @StateObject private var draft: BudgetDraft

    init(model: Model, app: String, budget: AppBudget?) {
        self.model = model
        self.app = app
        self.budget = budget
        _draft = StateObject(wrappedValue: BudgetDraft(budget))
    }

    var body: some View {
        let valid = (0.01...1_000_000).contains(draft.gigabytes)
        Card("Data budget", subtitle: "A notification when \(app) passes it") {
            if let budget {
                let used = model.usage(of: budget)
                let fraction = Double(used) / Double(max(budget.limitBytes, 1))
                VStack(alignment: .leading, spacing: 6) {
                    HStack {
                        Text("\(formatBytes(used)) of \(formatBytes(budget.limitBytes)) \(budget.period == .day ? "today" : "this month")")
                            .monospacedDigit()
                        Spacer()
                        if fraction >= 1 {
                            Label("Over", systemImage: "exclamationmark.triangle.fill")
                                .font(.caption.weight(.semibold))
                                .symbolRenderingMode(.multicolor)
                        }
                    }
                    ProgressBar(fraction: fraction, tint: fraction >= 1 ? Palette.warning : Palette.download(scheme))
                }
            }
            HStack(spacing: 8) {
                Picker("Period", selection: $draft.period) {
                    Text("Per day").tag(AppBudget.Period.day)
                    Text("Per month").tag(AppBudget.Period.month)
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .frame(width: 170)
                TextField("Limit", value: $draft.gigabytes, format: .number.precision(.fractionLength(0...2)))
                    .multilineTextAlignment(.trailing)
                    .frame(width: 64)
                    .accessibilityLabel("Limit in gigabytes")
                Text("GB").foregroundStyle(.secondary)
            }
            HStack(spacing: 8) {
                Button(budget == nil ? "Set Budget" : "Update") {
                    model.setBudget(AppBudget(app: app, period: draft.period,
                                              limitBytes: Int64(draft.gigabytes * Double(1 << 30))))
                }
                .disabled(!valid)
                if budget != nil {
                    Button("Remove", role: .destructive) { model.removeBudget(app: app) }
                }
                if !valid {
                    Text("Enter 0.01 to 1,000,000 GB").font(.caption).foregroundStyle(.secondary)
                }
            }
        }
    }
}
