/// The menu bar item (in the style chosen in Settings) and its popover.
import SwiftUI
import BandwiseCore

enum MenuBarStyle: String, CaseIterable, Identifiable {
    case stacked = "Upload over download"
    case inline = "Download and upload"
    case download = "Download only"
    case today = "Today's usage"
    case icon = "Icon only"

    var id: String { rawValue }
}

/// Renders the label as one template image: a fixed width stops neighbouring menu bar items from
/// shifting as numbers change, and template rendering follows the menu bar's light or dark tint.
struct MenuBarLabel: View {
    @Environment(\.openWindow) private var openWindow
    @ObservedObject var model: Model
    @ObservedObject var live: Live
    @AppStorage("menuBarStyle") private var style = MenuBarStyle.stacked
    private let rate = RateText()

    var body: some View {
        Image(nsImage: rendered)
            .onAppear {
                model.setWindowOpener { openWindow(id: "dashboard") }
            }
            .accessibilityLabel("Download \(rate(live.down)), upload \(rate(live.up))")
    }

    private var rendered: NSImage {
        let renderer = ImageRenderer(content: HStack(spacing: 3) {
            if model.costly != nil {
                Image(systemName: "personalhotspot").font(.system(size: 11, weight: .semibold))
            }
            content
        }
        .foregroundStyle(.black))
        renderer.scale = NSScreen.main?.backingScaleFactor ?? 2
        let image = renderer.nsImage ?? NSImage()
        image.isTemplate = true
        return image
    }

    @ViewBuilder private var content: some View {
        let widest = rate.bits ? "99.9 Mbps" : "1023 KB/s"
        switch style {
        case .stacked:
            VStack(alignment: .trailing, spacing: -1) {
                fixed("↑ " + rate(live.up), template: "↑ " + widest)
                fixed("↓ " + rate(live.down), template: "↓ " + widest)
            }
            .font(.system(size: 9.5, weight: .semibold).monospacedDigit())
            .frame(height: 22)
        case .inline:
            HStack(spacing: 6) {
                fixed("↓ " + rate(live.down), template: "↓ " + widest)
                fixed("↑ " + rate(live.up), template: "↑ " + widest)
            }
            .font(.system(size: 12, weight: .medium).monospacedDigit())
            .frame(height: 22)
        case .download:
            fixed("↓ " + rate(live.down), template: "↓ " + widest)
                .font(.system(size: 12, weight: .medium).monospacedDigit())
                .frame(height: 22)
        case .today:
            let today = model.total(.today)
            fixed(formatBytes(today.rx + today.tx), template: "999.9 MB")
                .font(.system(size: 12, weight: .medium).monospacedDigit())
                .frame(height: 22)
        case .icon:
            Image(systemName: "arrow.up.arrow.down.circle")
                .font(.system(size: 14, weight: .medium))
                .frame(width: 22, height: 22)
        }
    }

    private func fixed(_ text: String, template: String) -> some View {
        ZStack(alignment: .trailing) {
            Text(template).hidden()
            Text(text)
        }
    }
}

struct PopoverView: View {
    @Environment(\.openWindow) private var openWindow
    @Environment(\.colorScheme) private var scheme
    @ObservedObject var model: Model
    let live: Live
    @AppStorage("popoverPeriod") private var period = Period.today
    @AppStorage("monthlyLimitGB") private var monthlyLimit = 0.0
    @AppStorage("throttleDownMbps") private var throttleDown = 10
    @AppStorage("throttleUpMbps") private var throttleUp = 5
    private let rate = RateText()

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if let reason = model.costly {
                costlyBanner(reason).padding(16)
                Divider()
            }
            PopoverLiveSection(live: live, model: model).padding(16)
            Divider()
            usageSection.padding(16)
            Divider()
            appsSection.padding(16)
            Divider()
            footer.padding(.horizontal, 16).padding(.vertical, 12)
        }
        .frame(width: 360)
    }

    /// Shown while on a costly connection: what has been used on such connections today, and by which apps.
    private func costlyBanner(_ reason: String) -> some View {
        let apps = model.apps(.today, costlyOnly: true)
        let total = apps.reduce(0) { $0 + $1.total }
        return VStack(alignment: .leading, spacing: 8) {
            Label {
                VStack(alignment: .leading, spacing: 1) {
                    Text("Costly connection").font(.callout.weight(.semibold))
                    Text("\(reason) · \(formatBytes(total)) used on costly connections today")
                        .font(.caption).foregroundStyle(.secondary)
                }
            } icon: {
                Image(systemName: "personalhotspot").foregroundStyle(Palette.warning)
            }
            ForEach(apps.prefix(3)) { app in
                HStack(spacing: 8) {
                    AppIcon(image: model.icon(for: app.app), size: 16)
                    Text(app.app).lineLimit(1)
                    Spacer()
                    Text(formatBytes(app.total)).monospacedDigit().foregroundStyle(.secondary)
                }
                .font(.caption)
            }
        }
        .padding(10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Palette.warning.opacity(0.12), in: RoundedRectangle(cornerRadius: 8, style: .continuous))
    }

    private var usageSection: some View {
        let today = model.total(.today)
        let month = model.total(.month)
        let monthBytes = month.rx + month.tx
        return HStack(alignment: .top, spacing: 16) {
            VStack(alignment: .leading, spacing: 4) {
                Text("Today").font(.caption).foregroundStyle(.secondary)
                Text(formatBytes(today.rx + today.tx)).font(.title3.weight(.semibold)).monospacedDigit()
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            VStack(alignment: .leading, spacing: 4) {
                Text("This month").font(.caption).foregroundStyle(.secondary)
                Text(formatBytes(monthBytes)).font(.title3.weight(.semibold)).monospacedDigit()
                if monthlyLimit > 0 {
                    let fraction = Double(monthBytes) / (monthlyLimit * Double(1 << 30))
                    ProgressBar(fraction: fraction, tint: fraction >= 1 ? Palette.warning : Palette.download(scheme))
                    Text("of \(Int(monthlyLimit)) GB limit").font(.caption2).foregroundStyle(.secondary)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    private var appsSection: some View {
        let apps = Array(model.apps(period).prefix(6))
        let largest = max(1, apps.first?.total ?? 1)
        return VStack(alignment: .leading, spacing: 10) {
            Picker("Period", selection: $period) {
                ForEach([Period.today, .week, .month]) { Text($0.rawValue).tag($0) }
            }
            .pickerStyle(.segmented)
            .labelsHidden()

            if apps.isEmpty {
                Text("No usage recorded yet.").font(.callout).foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity, minHeight: 60)
            }
            ForEach(apps) { app in
                HStack(spacing: 10) {
                    AppIcon(image: model.icon(for: app.app))
                    VStack(alignment: .leading, spacing: 3) {
                        HStack {
                            Text(app.app).lineLimit(1)
                            Spacer()
                            Text(formatBytes(app.total)).monospacedDigit().foregroundStyle(.secondary)
                        }
                        .font(.callout)
                        ProgressBar(fraction: Double(app.total) / Double(largest), tint: Palette.download(scheme))
                            .frame(height: 4)
                    }
                }
                .accessibilityElement(children: .combine)
            }
        }
    }

    private var footer: some View {
        VStack(alignment: .leading, spacing: 10) {
            if let error = model.error {
                Label(error, systemImage: "exclamationmark.triangle.fill")
                    .font(.caption)
                    .foregroundStyle(.primary)
                    .symbolRenderingMode(.multicolor)
            }
            HStack {
                Toggle(isOn: Binding(get: { model.throttleOn },
                                     set: { model.setThrottle($0, downMbps: throttleDown, upMbps: throttleUp) })) {
                    VStack(alignment: .leading, spacing: 1) {
                        Text("Speed limit")
                        Text("\(throttleDown) Mbps down, \(throttleUp) Mbps up")
                            .font(.caption).foregroundStyle(.secondary)
                    }
                }
                .toggleStyle(.switch)
                .controlSize(.small)
            }
            HStack(spacing: 8) {
                Button {
                    openDashboard(nil)
                } label: {
                    Label("Open Dashboard", systemImage: "macwindow")
                }
                .buttonStyle(.borderedProminent)
                Spacer()
                Button {
                    openDashboard(.settings)
                } label: {
                    Image(systemName: "gearshape")
                }
                .help("Settings")
                .accessibilityLabel("Settings")
                Button {
                    model.stop()
                    NSApplication.shared.terminate(nil)
                } label: {
                    Image(systemName: "power")
                }
                .help("Quit Bandwise")
                .accessibilityLabel("Quit Bandwise")
            }
        }
    }

    private func openDashboard(_ section: DashboardSection?) {
        if let section { model.section = section }
        openWindow(id: "dashboard")
        NSApp.activate()
    }
}

/// Live speed at the top of the popover, redrawn on every sample without re-querying history.
struct PopoverLiveSection: View {
    @Environment(\.colorScheme) private var scheme
    @ObservedObject var live: Live
    let model: Model
    private let rate = RateText()

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(alignment: .top) {
                speed("Download", value: live.down, color: Palette.download(scheme), symbol: "arrow.down")
                Spacer()
                speed("Upload", value: live.up, color: Palette.upload(scheme), symbol: "arrow.up")
            }
            LiveChart(samples: Array(live.history.suffix(60)), compact: true)
                .frame(height: 44)
            ActiveApps(live: live, model: model, count: 3)
        }
    }

    private func speed(_ title: String, value: Int64, color: Color, symbol: String) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            HStack(spacing: 5) {
                Image(systemName: symbol).foregroundStyle(color).fontWeight(.bold)
                Text(title).foregroundStyle(.secondary)
            }
            .font(.caption)
            Text(rate(value))
                .font(.system(size: 22, weight: .semibold, design: .rounded))
                .monospacedDigit()
        }
        .accessibilityElement(children: .combine)
    }
}
