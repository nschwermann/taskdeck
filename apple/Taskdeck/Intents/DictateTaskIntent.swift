import AppIntents

/// Opens Taskdeck listening for a new task. Backs the Control Center and Lock
/// Screen control (and so the Action button), and the "Dictate a Task" shortcut.
///
/// It's built into the widget extension too, so the control can name it, but
/// because it opens the app it always runs in the app.
struct DictateTaskIntent: AppIntent {
    static let title: LocalizedStringResource = "Dictate a Task"
    static let description = IntentDescription("Opens Taskdeck listening for a new task, and adds it when you pause.")
    static let openAppWhenRun = true

    @MainActor
    func perform() async throws -> some IntentResult {
        DictationRequest.shared.request()
        return .result()
    }
}
