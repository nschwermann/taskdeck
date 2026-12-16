import SwiftUI
import TaskdeckKit
import UserNotifications

/// Settings: tabs on the Mac, one form on iPhone.
struct SettingsView: View {
    #if os(macOS)
    @Environment(AppModel.self) private var model

    var body: some View {
        TabView {
            Tab("General", systemImage: "gear") { GeneralSettingsView() }
            Tab("Calendar", systemImage: "calendar") {
                Form {
                    if let calendar = model.calendar {
                        CalendarSettingsSections(settings: calendar)
                    } else {
                        Text("Not signed in.")
                    }
                }
                .formStyle(.grouped)
                .frame(width: 460, height: 440)
                .task { await model.calendar?.load() }
            }
            Tab("Planning", systemImage: "sparkles") { PlanningSettingsView() }
        }
    }
    #else
    var body: some View { GeneralSettingsView() }
    #endif
}

/// The server, sync status, notifications and signing out.
private struct GeneralSettingsView: View {
    @Environment(AppModel.self) private var model
    #if os(macOS)
    @Environment(MacDictation.self) private var dictation
    #endif
    @State private var notifications: UNAuthorizationStatus = .notDetermined
    @State private var confirmSignOut = false

    var body: some View {
        Form {
            if let url = model.serverURL, let store = model.store {
                Section("Server") {
                    LabeledContent("Address", value: url.host() ?? url.absoluteString)
                    LabeledContent("Last synced") {
                        if let date = store.lastSynced {
                            Text(date, style: .relative) + Text(" ago")
                        } else {
                            Text("Not yet")
                        }
                    }
                    Button("Sync Now") { Task { await model.syncNow() } }
                        .disabled(store.isSyncing)
                }
                #if os(macOS)
                Section {
                    LabeledContent("Dictate a task") {
                        ShortcutRecorder(shortcut: Bindable(dictation).shortcut)
                    }
                } header: {
                    Text("Voice")
                } footer: {
                    Text(dictation.shortcutIsTaken
                        ? "Another app already uses that shortcut. Pick a different one."
                        : "Press the shortcut anywhere, say the task, and pause. Taskdeck adds it. Esc cancels.")
                        .leadingFooter()
                }
                #endif
                Section {
                    LabeledContent("Notifications", value: notificationText)
                    if notifications == .notDetermined {
                        Button("Allow Notifications") {
                            Task {
                                _ = await NotificationReminders.requestAuthorization()
                                await refreshStatus()
                            }
                        }
                    }
                } header: {
                    Text("Reminders")
                } footer: {
                    Text("Reminders are scheduled on this device after each sync, so they fire even when the app is closed.")
                        .leadingFooter()
                }
                #if os(iOS)
                if let calendar = model.calendar { CalendarSettingsSections(settings: calendar) }
                #endif
                Section {
                    Button("Sign Out…", role: .destructive) { confirmSignOut = true }
                } footer: {
                    Text("Signing out removes the token and this device's copy of your tasks. Your tasks stay on the server.")
                        .leadingFooter()
                }
            } else {
                Text("Not signed in.")
            }
        }
        .formStyle(.grouped)
        .task { await refreshStatus() }
        #if os(iOS)
        .task { await model.calendar?.load() }
        #endif
        .confirmationDialog("Sign out of Taskdeck?", isPresented: $confirmSignOut) {
            Button("Sign Out", role: .destructive) { model.signOut() }
        }
        #if os(macOS)
        .frame(width: 460)
        .fixedSize(horizontal: false, vertical: true)
        #endif
    }

    private var notificationText: String {
        switch notifications {
        case .authorized, .provisional, .ephemeral: "Allowed"
        case .denied: "Off (turn on in System Settings)"
        default: "Not asked yet"
        }
    }

    private func refreshStatus() async {
        notifications = await UNUserNotificationCenter.current().notificationSettings().authorizationStatus
    }
}

#if os(macOS)
/// Who plans the day, and what Claude Code on this Mac may read.
private struct PlanningSettingsView: View {
    @Environment(AppModel.self) private var model
    @AppStorage(PlannerSettings.engineKey) private var engine = PlannerSettings.defaultEngine
    @AppStorage(PlannerSettings.claudePathKey) private var claudePath = ""
    @AppStorage(PlannerSettings.notesFolderKey) private var notesFolder = ""
    @AppStorage(PlannerSettings.modelKey) private var claudeModel = ""
    @State private var serverAvailable: Bool?

    var body: some View {
        Form {
            Section {
                Picker("Plan with", selection: $engine) {
                    ForEach(PlannerEngine.allCases) { Text($0.title).tag($0) }
                }
                .pickerStyle(.radioGroup)
            } footer: {
                Text(engine == .server
                    ? "The server uses its own Claude API key and sees your tasks and calendar. \(serverNote)"
                    : "Claude Code runs on this Mac with your own sign-in. It reads your notes, never changes them, and gets no Taskdeck token.")
                    .leadingFooter()
            }
            Section("Claude Code on this Mac") {
                LabeledContent("Program") {
                    HStack {
                        Text(resolvedPath ?? "Not found").foregroundStyle(resolvedPath == nil ? .orange : .secondary).lineLimit(1).truncationMode(.middle)
                        Button("Choose…") { choose(directory: false) }
                    }
                }
                LabeledContent("Notes folder") {
                    HStack {
                        Text(notesFolder.isEmpty ? "None" : URL(filePath: notesFolder).lastPathComponent).foregroundStyle(.secondary).lineLimit(1)
                        Button("Choose…") { choose(directory: true) }
                        if !notesFolder.isEmpty {
                            Button("Clear") { notesFolder = "" }
                        }
                    }
                }
                TextField("Model", text: $claudeModel, prompt: Text("Default"))
                    .help("A model alias such as sonnet or opus; leave empty for Claude Code's default")
            }
        }
        .formStyle(.grouped)
        .frame(width: 460, height: 400)
        .task {
            serverAvailable = try? await model.planner?.planningAvailable()
        }
    }

    private var serverNote: String {
        switch serverAvailable {
        case true?: "It's set up."
        case false?: "It isn't set up on this server: it needs TASKDECK_CURATOR_API_KEY."
        case nil: ""
        }
    }

    private var resolvedPath: String? {
        claudePath.isEmpty ? ClaudeCodePlanner.findExecutable()?.path : claudePath
    }

    private func choose(directory: Bool) {
        let panel = NSOpenPanel()
        panel.canChooseDirectories = directory
        panel.canChooseFiles = !directory
        panel.allowsMultipleSelection = false
        panel.showsHiddenFiles = !directory
        panel.prompt = "Choose"
        panel.message = directory ? "Pick the folder of notes Claude Code may read when planning." : "Pick the claude program."
        guard panel.runModal() == .OK, let url = panel.url else { return }
        if directory { notesFolder = url.path } else { claudePath = url.path }
    }
}
#endif
