/// Devices: everything seen on the local network, with names the user can set.
import SwiftUI
import BandwiseCore

final class DevicesPageState: ObservableObject {
    @Published var editing: String?
    @Published var draft = ""
}

struct DevicesPage: View {
    @ObservedObject var model: Model
    @StateObject private var state = DevicesPageState()

    var body: some View {
        content.onAppear {
            if model.localNetworkBlocked { model.scanDevices() }
        }
    }

    @ViewBuilder private var content: some View {
        let devices = model.devices()
        let online = devices.filter(isOnline)
        Page("Devices", subtitle: "\(online.count) online now, \(devices.count) seen on this network") {
            HStack(spacing: 10) {
                if let lastScan = model.lastScan {
                    Text("Scanned \(lastScan.formatted(.relative(presentation: .named)))")
                        .font(.caption).foregroundStyle(.secondary)
                }
                Button {
                    model.scanDevices()
                } label: {
                    if model.scanning {
                        ProgressView().controlSize(.small)
                    } else {
                        Label("Scan Now", systemImage: "arrow.clockwise")
                    }
                }
                .disabled(model.scanning)
            }
        } content: {
            Label {
                Text("Only your router knows how much data each device uses. This list shows which devices are on the network and when they were last seen.")
            } icon: {
                Image(systemName: "info.circle")
            }
            .font(.callout)
            .foregroundStyle(.secondary)

            if model.localNetworkBlocked {
                Card {
                    Label {
                        VStack(alignment: .leading, spacing: 6) {
                            Text("Bandwise needs Local Network access to see devices").font(.headline)
                            Text("Turn on Bandwise in System Settings › Privacy & Security › Local Network, then press Scan Now.")
                                .foregroundStyle(.secondary)
                            Button("Open Local Network Settings") {
                                NSWorkspace.shared.open(URL(string:
                                    "x-apple.systempreferences:com.apple.preference.security?Privacy_LocalNetwork")!)
                            }
                            .padding(.top, 4)
                        }
                    } icon: {
                        Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(Palette.warning)
                    }
                }
            }

            Card {
                header
                Divider()
                if devices.isEmpty {
                    Text("No devices found yet. Press Scan Now, and allow Local Network access if macOS asks.")
                        .foregroundStyle(.secondary)
                        .frame(maxWidth: .infinity, minHeight: 120)
                }
                ForEach(devices) { device in
                    row(device)
                    if device.id != devices.last?.id { Divider().opacity(0.5) }
                }
            }
        }
    }

    private func isOnline(_ device: SeenDevice) -> Bool {
        guard let lastScan = model.lastScan else { return Date().timeIntervalSince(device.lastSeen) < 600 }
        return device.lastSeen >= lastScan.addingTimeInterval(-60)
    }

    private var header: some View {
        HStack(spacing: 12) {
            Text("Device").frame(maxWidth: .infinity, alignment: .leading)
            Text("IP address").frame(width: 120, alignment: .leading)
            Text("Hardware address").frame(width: 150, alignment: .leading)
            Text("First seen").frame(width: 110, alignment: .leading)
            Text("Last seen").frame(width: 110, alignment: .leading)
        }
        .font(.caption.weight(.semibold))
        .foregroundStyle(.secondary)
        .padding(.horizontal, 8)
    }

    private func row(_ device: SeenDevice) -> some View {
        let online = isOnline(device)
        return HStack(spacing: 12) {
            HStack(spacing: 10) {
                Image(systemName: symbol(device))
                    .font(.title3)
                    .foregroundStyle(.secondary)
                    .frame(width: 26)
                VStack(alignment: .leading, spacing: 2) {
                    if state.editing == device.mac {
                        TextField("Name", text: $state.draft)
                            .textFieldStyle(.roundedBorder)
                            .onSubmit { save(device) }
                    } else {
                        HStack(spacing: 6) {
                            Text(device.displayName).lineLimit(1)
                            if let badge = badge(device) {
                                Text(badge)
                                    .font(.caption2.weight(.semibold))
                                    .padding(.horizontal, 6).padding(.vertical, 1)
                                    .background(.quaternary, in: Capsule())
                            }
                        }
                    }
                    HStack(spacing: 4) {
                        Circle().fill(online ? Palette.online : Color.secondary.opacity(0.4)).frame(width: 7, height: 7)
                        Text(online ? "Online" : "Offline").font(.caption).foregroundStyle(.secondary)
                    }
                }
                Spacer()
                if state.editing == device.mac {
                    Button("Save") { save(device) }
                    Button("Cancel") { state.editing = nil }
                } else {
                    Button("Rename") {
                        state.draft = device.label ?? ""
                        state.editing = device.mac
                    }
                    .buttonStyle(.borderless)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            Text(device.ip).frame(width: 120, alignment: .leading)
            Text(device.mac).font(.callout.monospaced()).frame(width: 150, alignment: .leading)
            Text(device.firstSeen.formatted(date: .abbreviated, time: .omitted)).frame(width: 110, alignment: .leading)
            Text(online ? "Now" : device.lastSeen.formatted(.relative(presentation: .named)))
                .frame(width: 110, alignment: .leading)
        }
        .monospacedDigit()
        .padding(.horizontal, 8)
        .padding(.vertical, 6)
    }

    private func save(_ device: SeenDevice) {
        model.renameDevice(mac: device.mac, to: state.draft)
        state.editing = nil
    }

    private func badge(_ device: SeenDevice) -> String? {
        if device.ip == model.route?.gateway { return "Router" }
        if let route = model.route, device.ip == ipv4Address(interface: route.interface)?.ip { return "This Mac" }
        return nil
    }

    private func symbol(_ device: SeenDevice) -> String {
        if device.ip == model.route?.gateway { return "wifi.router" }
        let name = device.displayName.lowercased()
        if name.contains("tv") { return "tv" }
        if name.contains("iphone") || name.contains("phone") || name.contains("android") { return "iphone" }
        if name.contains("ipad") || name.contains("tab") { return "ipad" }
        if name.contains("mac") || name.contains("laptop") || name.contains("pc") { return "laptopcomputer" }
        return "questionmark.circle"
    }
}
