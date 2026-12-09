import Foundation
import UserNotifications

/// Keeps the device's scheduled reminders in step with the tasks.
public protocol ReminderScheduling: Sendable {
    /// Schedules a notification for each open task with a future reminder, and
    /// removes any that no longer apply.
    func reschedule(_ tasks: [TaskItem]) async
}

/// Reminders as local notifications. Each device schedules its own, so they
/// fire even when the app isn't running.
public struct NotificationReminders: ReminderScheduling {
    /// iOS keeps at most 64 pending notifications per app.
    static let limit = 60
    static let prefix = "taskdeck.reminder."

    public init() {}

    /// Asks permission to show notifications, once.
    public static func requestAuthorization() async -> Bool {
        (try? await UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound, .badge])) ?? false
    }

    public func reschedule(_ tasks: [TaskItem]) async {
        let center = UNUserNotificationCenter.current()
        let wanted = Self.plan(tasks, now: .now)
        let wantedIDs = Set(wanted.map(\.identifier))
        let existing = Set(await center.pendingNotificationRequests().map(\.identifier).filter { $0.hasPrefix(Self.prefix) })
        center.removePendingNotificationRequests(withIdentifiers: Array(existing.subtracting(wantedIDs)))
        for reminder in wanted where !existing.contains(reminder.identifier) {
            let content = UNMutableNotificationContent()
            content.title = reminder.title
            content.body = reminder.body
            content.sound = .default
            content.threadIdentifier = "taskdeck"
            content.userInfo = ["taskID": reminder.taskID]
            let components = Calendar.current.dateComponents([.year, .month, .day, .hour, .minute, .second], from: reminder.fireAt)
            let trigger = UNCalendarNotificationTrigger(dateMatching: components, repeats: false)
            try? await center.add(UNNotificationRequest(identifier: reminder.identifier, content: content, trigger: trigger))
        }
    }

    /// One planned notification.
    struct Reminder: Equatable {
        var taskID: String
        var identifier: String
        var fireAt: Date
        var title: String
        var body: String
    }

    /// The soonest future reminders of open tasks. The identifier includes the
    /// time, so moving a reminder replaces its notification.
    static func plan(_ tasks: [TaskItem], now: Date) -> [Reminder] {
        tasks
            .compactMap { task -> Reminder? in
                guard !task.isDone, let fireAt = task.remindAt, fireAt > now else { return nil }
                let body = task.notes.split(separator: "\n").first.map(String.init) ?? ""
                return Reminder(
                    taskID: task.id,
                    identifier: "\(prefix)\(task.id).\(Int(fireAt.timeIntervalSince1970))",
                    fireAt: fireAt,
                    title: task.title,
                    body: body
                )
            }
            .sorted { $0.fireAt < $1.fireAt }
            .prefix(limit)
            .map { $0 }
    }
}
