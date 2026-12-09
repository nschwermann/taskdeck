import AppIntents
import TaskdeckKit

/// Adds a task without opening the app: "Hey Siri, add a task in Taskdeck",
/// then say it. The server's curator, if it has one, turns "remind me to call
/// Sam at 5 tomorrow" into a dated task with a reminder.
struct AddTaskIntent: AppIntent {
    static let title: LocalizedStringResource = "Add Task"
    static let description = IntentDescription("Adds a task to Taskdeck's default list.")

    @Parameter(title: "Task", requestValueDialog: "What's the task?")
    var text: String

    static var parameterSummary: some ParameterSummary {
        Summary("Add \(\.$text) to Taskdeck")
    }

    func perform() async throws -> some IntentResult & ProvidesDialog {
        let title = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !title.isEmpty else { throw AddTaskError.empty }
        guard let credentials = CredentialStore().load() else { throw AddTaskError.signedOut }
        let remote = APIRemote(serverURL: credentials.serverURL, token: credentials.token)
        // No list: the server files it in the default one.
        _ = try await remote.createTask(TaskDraft(title: title, listID: nil))
        // If the app is running, show the task now rather than at the next sync.
        await MainActor.run { NotificationCenter.default.post(name: .taskdeckChangedElsewhere, object: nil) }
        return .result(dialog: "Added.")
    }
}

extension Notification.Name {
    /// Something outside the store (a shortcut, Siri) wrote to the server.
    static let taskdeckChangedElsewhere = Notification.Name("TaskdeckChangedElsewhere")
}

enum AddTaskError: LocalizedError {
    case empty, signedOut

    var errorDescription: String? {
        switch self {
        case .empty: "There was no task to add."
        case .signedOut: "Open Taskdeck and sign in first."
        }
    }
}

/// The phrases Siri and Spotlight offer without any setup.
struct TaskdeckShortcuts: AppShortcutsProvider {
    static var appShortcuts: [AppShortcut] {
        AppShortcut(
            intent: AddTaskIntent(),
            phrases: [
                "Add a task in \(.applicationName)",
                "Add to \(.applicationName)",
                "New \(.applicationName) task",
            ],
            shortTitle: "Add Task",
            systemImageName: "plus.circle"
        )
        AppShortcut(
            intent: DictateTaskIntent(),
            phrases: ["Dictate a task in \(.applicationName)"],
            shortTitle: "Dictate a Task",
            systemImageName: "mic"
        )
    }
}
