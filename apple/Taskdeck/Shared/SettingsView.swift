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
