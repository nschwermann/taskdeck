import SwiftUI
import TaskdeckKit
import UserNotifications

@main
struct TaskdeckMacApp: App {
    @State private var model: AppModel
    @State private var dictation: MacDictation
    @Environment(\.scenePhase) private var phase

    init() {
        UNUserNotificationCenter.current().delegate = NotificationPresenter.shared
        let model = AppModel()
        _model = State(initialValue: model)
        _dictation = State(initialValue: MacDictation(model: model))
    }

    var body: some Scene {
        Window("Taskdeck", id: "main") {
            RootView()
                .environment(model)
                .frame(minWidth: 760, minHeight: 460)
                .onOpenURL { url in
                    if AppLink(url) == .dictate { DictationRequest.shared.request() }
                }
        }
        .commands { TaskCommands(model: model) }
        .onChange(of: phase, initial: true) {
            // The menu bar extra keeps the app running, so it syncs in the
            // background too, just less often.
            model.startSyncing(every: phase == .active ? .seconds(60) : .seconds(300))
        }

        MenuBarExtra {
            MenuBarView()
                .environment(model)
        } label: {
            MenuBarLabel()
                .environment(model)
        }
        .menuBarExtraStyle(.window)

        Settings {
            SettingsView()
                .environment(model)
                .environment(dictation)
        }
    }
}

struct TaskCommands: Commands {
    let model: AppModel
    @FocusedValue(\.newTaskAction) private var newTask

    var body: some Commands {
        CommandGroup(replacing: .newItem) {
            Button("New Task") { newTask?() }
                .keyboardShortcut("n")
                .disabled(newTask == nil)
        }
        CommandGroup(after: .toolbar) {
            Button("Sync Now") { Task { await model.syncNow() } }
                .keyboardShortcut("r")
        }
    }
}
