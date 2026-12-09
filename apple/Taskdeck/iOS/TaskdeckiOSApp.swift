import SwiftUI
import TaskdeckKit
import UserNotifications

@main
struct TaskdeckiOSApp: App {
    @State private var model = AppModel()
    @Environment(\.scenePhase) private var phase

    init() {
        UNUserNotificationCenter.current().delegate = NotificationPresenter.shared
    }

    var body: some Scene {
        WindowGroup {
            RootView()
                .environment(model)
                .onOpenURL { url in
                    if AppLink(url) == .dictate { DictationRequest.shared.request() }
                }
        }
        .onChange(of: phase, initial: true) {
            if phase == .active { model.startSyncing(every: .seconds(60)) } else { model.stopSyncing() }
        }
    }
}
