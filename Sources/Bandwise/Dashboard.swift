/// The dashboard window: a sidebar of sections. While it is open the app shows in the Dock and app switcher.
import SwiftUI

struct DashboardView: View {
    @ObservedObject var model: Model

    var body: some View {
        NavigationSplitView {
            List(DashboardSection.allCases, selection: Binding(get: { model.section }, set: { model.section = $0 ?? .overview })) {
                Label($0.rawValue, systemImage: $0.symbol).tag($0)
            }
            .navigationSplitViewColumnWidth(min: 180, ideal: 200)
        } detail: {
            DashboardPage(model: model, section: model.section)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                .background(Color(nsColor: .windowBackgroundColor))
        }
        .frame(minWidth: 960, minHeight: 640)
        .onAppear {
            NSApp.setActivationPolicy(.regular)
            NSApp.activate()
        }
        .onDisappear {
            NSApp.setActivationPolicy(.accessory)
        }
    }
}

struct DashboardPage: View {
    @ObservedObject var model: Model
    let section: DashboardSection

    var body: some View {
        switch section {
        case .overview: OverviewPage(model: model)
        case .apps: AppsPage(model: model)
        case .activity: ActivityPage(model: model)
        case .devices: DevicesPage(model: model)
        case .speedTest: SpeedTestPage(model: model)
        case .settings: SettingsPage(model: model)
        }
    }
}
