/// Entry point: the menu bar item with its popover, and the dashboard window.
import SwiftUI

@main
struct BandwiseApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) private var delegate
    @StateObject private var model = Model.shared

    var body: some Scene {
        MenuBarExtra {
            PopoverView(model: model, live: model.live)
        } label: {
            MenuBarLabel(model: model, live: model.live)
        }
        .menuBarExtraStyle(.window)

        Window("Bandwise", id: "dashboard") {
            DashboardView(model: model)
        }
        .defaultSize(width: 1200, height: 840)
        .defaultLaunchBehavior(.suppressed)
    }
}

final class AppDelegate: NSObject, NSApplicationDelegate {
    private var launchedAtLogin = false

    func applicationWillFinishLaunching(_ notification: Notification) {
        launchedAtLogin = LoginItem.launchedAtLogin()
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        MainActor.assumeIsolated {
            #if DEBUG
            let args = CommandLine.arguments
            if let index = args.firstIndex(of: "--snapshot"), index + 1 < args.count {
                Snapshot.run(model: .shared, to: args[index + 1])
                return
            }
            #endif
            if !launchedAtLogin { Model.shared.showDashboard() }
        }
    }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows: Bool) -> Bool {
        MainActor.assumeIsolated { Model.shared.showDashboard() }
        return false
    }

    func applicationWillTerminate(_ notification: Notification) {
        MainActor.assumeIsolated { Model.shared.stop() }
    }
}
