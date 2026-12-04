/// Shared visual language: series and status colours, cards, stat tiles, app icons and page layout.
import SwiftUI
import BandwiseCore

extension Color {
    init(hex: UInt32) {
        self.init(.sRGB, red: Double(hex >> 16 & 255) / 255, green: Double(hex >> 8 & 255) / 255,
                  blue: Double(hex & 255) / 255)
    }
}

/// Chart colours, validated for colour-blind separation and contrast in both appearances.
enum Palette {
    static func download(_ scheme: ColorScheme) -> Color { Color(hex: scheme == .dark ? 0x338CED : 0x257DE0) }
    static func upload(_ scheme: ColorScheme) -> Color { Color(hex: scheme == .dark ? 0xE76624 : 0xF47230) }
    static func good(_ scheme: ColorScheme) -> Color { Color(hex: scheme == .dark ? 0x53C556 : 0x006C10) }
    static let warning = Color(hex: 0xFBB315)
    static let online = Color(hex: 0x0AAC23)

    /// Sequential blue ramp, lightest to darkest in light mode and dimmest to brightest in dark mode.
    static func ramp(_ scheme: ColorScheme) -> [Color] {
        (scheme == .dark
            ? [0x1757AC, 0x2370CD, 0x338CED, 0x6AABF1, 0xB6D5F8]
            : [0xCCE3FD, 0x9DC8F7, 0x519CED, 0x2370CD, 0x0F4A96]).map(Color.init(hex:))
    }

    static func empty(_ scheme: ColorScheme) -> Color { Color(hex: scheme == .dark ? 0x2A2A2A : 0xEFEFEF) }
}

/// Speeds in the unit chosen in Settings.
struct RateText: DynamicProperty {
    @AppStorage("speedInBits") var bits = true

    func callAsFunction(_ bytesPerSecond: Int64) -> String { formatRate(bytesPerSecond, bits: bits) }
}

struct Card<Content: View>: View {
    let title: String?
    let subtitle: String?
    let content: Content

    init(_ title: String? = nil, subtitle: String? = nil, @ViewBuilder content: () -> Content) {
        self.title = title
        self.subtitle = subtitle
        self.content = content()
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            if let title {
                VStack(alignment: .leading, spacing: 2) {
                    Text(title).font(.headline)
                    if let subtitle {
                        Text(subtitle).font(.subheadline).foregroundStyle(.secondary)
                    }
                }
            }
            content
        }
        .padding(16)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous).strokeBorder(.primary.opacity(0.07)))
    }
}

struct StatTile: View {
    @Environment(\.colorScheme) private var scheme
    let title: String
    let symbol: String
    let value: String
    var caption: String?
    var progress: Double?

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Label(title, systemImage: symbol)
                .font(.subheadline.weight(.medium))
                .foregroundStyle(.secondary)
            Text(value)
                .font(.system(size: 28, weight: .semibold, design: .rounded))
                .monospacedDigit()
                .lineLimit(1)
                .minimumScaleFactor(0.6)
            if let progress {
                ProgressBar(fraction: progress, tint: progress >= 1 ? Palette.warning : Palette.download(scheme))
            }
            if let caption {
                Text(caption).font(.caption).foregroundStyle(.secondary)
            }
        }
        .padding(16)
        .frame(maxWidth: .infinity, minHeight: 118, alignment: .topLeading)
        .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous).strokeBorder(.primary.opacity(0.07)))
        .accessibilityElement(children: .combine)
    }
}

struct ProgressBar: View {
    let fraction: Double
    let tint: Color

    var body: some View {
        GeometryReader { geo in
            ZStack(alignment: .leading) {
                Capsule().fill(.primary.opacity(0.08))
                Capsule().fill(tint).frame(width: max(4, geo.size.width * min(1, max(0, fraction))))
            }
        }
        .frame(height: 6)
        .accessibilityValue("\(Int(fraction * 100)) percent")
    }
}

struct AppIcon: View {
    let image: NSImage
    var size: CGFloat = 20

    var body: some View {
        Image(nsImage: image)
            .resizable()
            .aspectRatio(contentMode: .fit)
            .frame(width: size, height: size)
            .foregroundStyle(.secondary)
            .accessibilityHidden(true)
    }
}

/// Download and upload legend entries; the swatch carries the colour, the label stays in text ink.
struct SeriesLegend: View {
    @Environment(\.colorScheme) private var scheme
    var downValue: String?
    var upValue: String?

    var body: some View {
        HStack(spacing: 16) {
            entry("Download", value: downValue, color: Palette.download(scheme))
            entry("Upload", value: upValue, color: Palette.upload(scheme))
        }
        .font(.caption)
    }

    private func entry(_ name: String, value: String?, color: Color) -> some View {
        HStack(spacing: 6) {
            RoundedRectangle(cornerRadius: 2).fill(color).frame(width: 10, height: 10)
            Text(name).foregroundStyle(.secondary)
            if let value { Text(value).monospacedDigit() }
        }
    }
}

struct SnapshotModeKey: EnvironmentKey {
    static let defaultValue = false
}

extension EnvironmentValues {
    /// True while rendering pages to images, where scroll views would clip the content.
    var snapshotMode: Bool {
        get { self[SnapshotModeKey.self] }
        set { self[SnapshotModeKey.self] = newValue }
    }
}

struct Page<Content: View, Accessory: View>: View {
    @Environment(\.snapshotMode) private var snapshotMode
    let title: String
    let subtitle: String
    let accessory: Accessory
    let content: Content

    init(_ title: String, subtitle: String, @ViewBuilder accessory: () -> Accessory,
         @ViewBuilder content: () -> Content) {
        self.title = title
        self.subtitle = subtitle
        self.accessory = accessory()
        self.content = content()
    }

    var body: some View {
        if snapshotMode {
            stack
        } else {
            ScrollView { stack }
        }
    }

    private var stack: some View {
        VStack(alignment: .leading, spacing: 20) {
            HStack(alignment: .firstTextBaseline) {
                VStack(alignment: .leading, spacing: 4) {
                    Text(title).font(.largeTitle.weight(.bold))
                    Text(subtitle).foregroundStyle(.secondary)
                }
                Spacer()
                accessory
            }
            content
        }
        .padding(28)
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

extension Page where Accessory == EmptyView {
    init(_ title: String, subtitle: String, @ViewBuilder content: () -> Content) {
        self.init(title, subtitle: subtitle, accessory: { EmptyView() }, content: content)
    }
}

/// View-local state, since this toolchain cannot expand SwiftUI's `@State` macro.
final class Box<Value>: ObservableObject {
    @Published var value: Value

    init(_ value: Value) {
        self.value = value
    }
}

/// An app's live download and upload rate; observes only the live samples so it redraws on its own.
struct AppRateLabel: View {
    @ObservedObject var live: Live
    let app: String
    private let rate = RateText()

    var body: some View {
        if let current = live.appRates[app] {
            Text("↓ \(rate(current.down))  ↑ \(rate(current.up))")
                .monospacedDigit()
                .accessibilityLabel("Now: download \(rate(current.down)), upload \(rate(current.up))")
        } else {
            Text("Idle").foregroundStyle(.tertiary)
        }
    }
}

/// The apps using the network right now, with their live rates.
struct ActiveApps: View {
    @ObservedObject var live: Live
    let model: Model
    var count = 5
    private let rate = RateText()

    var body: some View {
        let top = live.topApps(count)
        VStack(alignment: .leading, spacing: 6) {
            Text("Active now").font(.caption.weight(.semibold)).foregroundStyle(.secondary)
            if top.isEmpty {
                Text("No app is using the network.").font(.caption).foregroundStyle(.secondary)
            }
            ForEach(top, id: \.app) { current in
                HStack(spacing: 8) {
                    AppIcon(image: model.icon(for: current.app), size: 16)
                    Text(current.app).lineLimit(1)
                    Spacer()
                    Text("↓ \(rate(current.down))  ↑ \(rate(current.up))").monospacedDigit().foregroundStyle(.secondary)
                }
                .font(.caption)
                .accessibilityElement(children: .combine)
            }
        }
    }
}
