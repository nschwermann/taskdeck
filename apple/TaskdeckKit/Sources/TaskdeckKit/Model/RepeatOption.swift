import Foundation

/// A ready-made repeat rule for the Repeat picker, such as "Every week on
/// Thursday". Its `rule` is spelled the way the server stores it, so a task's
/// current rule can be matched against the list.
public struct RepeatOption: Hashable, Sendable, Identifiable {
    public var id: String { rule }
    /// What the picker shows.
    public let title: String
    /// The rule, in the server's canonical spelling.
    public let rule: String

    private static let weekdays = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"]
    private static let months = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"]

    /// The usual choices for a task due on `day`: daily, weekdays, and weekly,
    /// fortnightly, monthly and yearly on that day.
    public static func presets(for day: DueDate, locale: Locale = .current) -> [RepeatOption] {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: "UTC")!
        calendar.locale = locale
        let weekday = calendar.component(.weekday, from: day.startOfDay(in: calendar)) - 1
        let weekdayName = calendar.weekdaySymbols[weekday]
        let ordinal = NumberFormatter()
        ordinal.numberStyle = .ordinal
        ordinal.locale = locale
        let dayOrdinal = ordinal.string(from: NSNumber(value: day.day)) ?? String(day.day)
        let monthName = calendar.shortMonthSymbols[day.month - 1]
        return [
            RepeatOption(title: "Every day", rule: "every day"),
            RepeatOption(title: "Every weekday (Mon–Fri)", rule: "every weekday"),
            RepeatOption(title: "Every week on \(weekdayName)", rule: "every week on \(weekdays[weekday])"),
            RepeatOption(title: "Every 2 weeks on \(weekdayName)", rule: "every 2 weeks on \(weekdays[weekday])"),
            RepeatOption(title: "Every month on the \(dayOrdinal)", rule: "every month on day \(day.day)"),
            RepeatOption(title: "Every year on \(monthName) \(day.day)", rule: "every year on \(months[day.month - 1]) \(day.day)"),
        ]
    }
}
