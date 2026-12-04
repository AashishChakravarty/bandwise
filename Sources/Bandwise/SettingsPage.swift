/// Settings: menu bar display, alert limits, the speed limit, device scanning and login launch.
import SwiftUI
import BandwiseCore

final class SettingsPageState: ObservableObject {
    @Published var openAtLogin = LoginItem.isEnabled
}

struct SettingsPage: View {
    @ObservedObject var model: Model
    @StateObject private var state = SettingsPageState()
    @AppStorage("menuBarStyle") private var style = MenuBarStyle.stacked
    @AppStorage("speedInBits") private var bits = true
    @AppStorage("dailyLimitGB") private var dailyLimit = 0.0
    @AppStorage("monthlyLimitGB") private var monthlyLimit = 0.0
    @AppStorage("throttleDownMbps") private var throttleDown = 10
    @AppStorage("throttleUpMbps") private var throttleUp = 5
    @AppStorage("scanDevices") private var scanDevices = true

    var body: some View {
        Form {
            SwiftUI.Section("Menu bar") {
                Picker("Show", selection: $style) {
                    ForEach(MenuBarStyle.allCases) { Text($0.rawValue).tag($0) }
                }
                Picker("Speed unit", selection: $bits) {
                    Text("Megabits per second (Mbps)").tag(true)
                    Text("Megabytes per second (MB/s)").tag(false)
                }
            }
            SwiftUI.Section {
                gbField("Daily limit", value: $dailyLimit)
                gbField("Monthly limit", value: $monthlyLimit)
            } header: {
                Text("Usage alerts")
            } footer: {
                Text("A notification when this Mac's usage passes a limit. 0 turns an alert off. The monthly limit also drives the forecast on the Overview.")
            }
            SwiftUI.Section {
                let budgets = model.budgets()
                if budgets.isEmpty {
                    Text("No app budgets yet.").foregroundStyle(.secondary)
                }
                ForEach(budgets) { budget in
                    LabeledContent {
                        Button("Remove") { model.removeBudget(app: budget.app) }
                    } label: {
                        Text(budget.app)
                        Text("\(formatBytes(budget.limitBytes)) per \(budget.period == .day ? "day" : "month")")
                    }
                }
            } header: {
                Text("App data budgets")
            } footer: {
                Text("Set a budget from an app's details on the Apps page. Budgets send a notification; they don't block the app.")
            }
            SwiftUI.Section {
                Toggle("Limit this Mac's speed", isOn: Binding(
                    get: { model.throttleOn },
                    set: { model.setThrottle($0, downMbps: throttleDown, upMbps: throttleUp) }))
                mbpsField("Download", value: $throttleDown)
                mbpsField("Upload", value: $throttleUp)
            } header: {
                Text("Speed limit")
            } footer: {
                Text("Caps every app on this Mac. Turning it on or off asks for your administrator password. Change the numbers while it is off.")
            }
            SwiftUI.Section {
                Toggle("Look for devices every 5 minutes", isOn: $scanDevices)
            } header: {
                Text("Devices")
            } footer: {
                Text("Sends one empty packet to each address on your home network so devices show up. Only runs on private networks of up to 1,024 addresses.")
            }
            SwiftUI.Section("General") {
                Toggle("Open at login", isOn: Binding(get: { state.openAtLogin }, set: setOpenAtLogin))
                LabeledContent("History") {
                    Button("Show in Finder") {
                        let dir = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
                            .appendingPathComponent("Bandwise")
                        NSWorkspace.shared.activateFileViewerSelecting([dir.appendingPathComponent("usage.sqlite")])
                    }
                }
            }
            if let error = model.error {
                SwiftUI.Section {
                    Label(error, systemImage: "exclamationmark.triangle.fill").symbolRenderingMode(.multicolor)
                }
            }
        }
        .formStyle(.grouped)
        .frame(maxWidth: 680)
        .navigationTitle("Settings")
    }

    private func gbField(_ title: String, value: Binding<Double>) -> some View {
        TextField(title, value: value, format: .number.precision(.fractionLength(0...1)))
            .multilineTextAlignment(.trailing)
            .overlay(alignment: .trailing) { Text("GB").foregroundStyle(.secondary).offset(x: 28) }
            .padding(.trailing, 28)
    }

    private func mbpsField(_ title: String, value: Binding<Int>) -> some View {
        TextField(title, value: value, format: .number)
            .multilineTextAlignment(.trailing)
            .overlay(alignment: .trailing) { Text("Mbps").foregroundStyle(.secondary).offset(x: 40) }
            .padding(.trailing, 40)
            .disabled(model.throttleOn)
    }

    private func setOpenAtLogin(_ enabled: Bool) {
        do {
            try LoginItem.set(enabled)
            model.error = nil
        } catch {
            model.error = "Could not change Open at login: \(error.localizedDescription)"
        }
        state.openAtLogin = LoginItem.isEnabled
    }
}
