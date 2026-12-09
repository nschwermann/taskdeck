import Foundation

/// The reminder choices for a task with a due time, as minutes before it.
public enum ReminderOption {
    /// At the due time, 5, 10, 15 and 30 minutes, an hour and a day before.
    public static let presets = [0, 5, 10, 15, 30, 60, 1440]

    /// "At time of task", "10 minutes before", "1 hour before", "2 days before".
    public static func label(minutes: Int) -> String {
        switch minutes {
        case 0: return "At time of task"
        case let m where m % 1440 == 0: return count(m / 1440, "day") + " before"
        case let m where m % 60 == 0: return count(m / 60, "hour") + " before"
        default: return count(minutes, "minute") + " before"
        }
    }

    private static func count(_ n: Int, _ unit: String) -> String {
        "\(n) \(unit)\(n == 1 ? "" : "s")"
    }
}
