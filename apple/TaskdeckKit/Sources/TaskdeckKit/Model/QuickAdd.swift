import Foundation

/// Parses a one-line quick add such as `Pay rent @tomorrow !2 #proj/home #bills`.
///
/// - `#proj/<slug>` and `#cat/<slug>` set the project and category (by slug).
/// - `#<tag>` adds a free tag.
/// - `!1` to `!3` set the priority.
/// - `@today`, `@tomorrow`, a weekday such as `@fri`, or `@YYYY-MM-DD` set the
///   due date; `@HH:MM` adds a time.
///
/// Anything else is the title. Tokens that don't parse stay in the title.
public struct QuickAdd: Equatable, Sendable {
    public var title: String
    public var projectSlug: String?
    public var categorySlug: String?
    public var tags: [String] = []
    public var priority: Int?
    public var dueDate: DueDate?
    public var dueTime: DueTime?

    public init(_ text: String, today: DueDate, calendar: Calendar = .current) {
        var words: [Substring] = []
        title = ""
        for word in text.split(separator: " ", omittingEmptySubsequences: true) {
            if word.hasPrefix("#proj/"), let slug = Self.slug(word.dropFirst(6)) {
                projectSlug = slug
            } else if word.hasPrefix("#cat/"), let slug = Self.slug(word.dropFirst(5)) {
                categorySlug = slug
            } else if word.hasPrefix("#"), let tag = Self.slug(word.dropFirst()) {
                if !tags.contains(tag) { tags.append(tag) }
            } else if word.count == 2, word.hasPrefix("!"), let level = Int(word.dropFirst()), (1...3).contains(level) {
                priority = level
            } else if word.hasPrefix("@"), let time = DueTime(String(word.dropFirst())) {
                dueTime = time
            } else if word.hasPrefix("@"), let date = Self.date(word.dropFirst().lowercased(), today: today, calendar: calendar) {
                dueDate = date
            } else {
                words.append(word)
            }
        }
        title = words.joined(separator: " ")
        // A time alone means today.
        if dueTime != nil && dueDate == nil { dueDate = today }
    }

    private static func slug(_ text: Substring) -> String? {
        let parts = text.split(separator: "-", omittingEmptySubsequences: false)
        let valid = !parts.isEmpty && parts.allSatisfy { part in
            !part.isEmpty && part.allSatisfy { ("a"..."z").contains($0) || ("0"..."9").contains($0) }
        }
        return valid ? String(text) : nil
    }

    private static let weekdays = ["sunday", "monday", "tuesday", "wednesday", "thursday", "friday", "saturday"]

    private static func date(_ word: String, today: DueDate, calendar: Calendar) -> DueDate? {
        switch word {
        case "today": return today
        case "tomorrow": return today.adding(days: 1, calendar: calendar)
        default: break
        }
        if word.count >= 3, let index = weekdays.firstIndex(where: { $0.hasPrefix(word) }) {
            // The next such day, never today.
            let current = calendar.component(.weekday, from: today.startOfDay(in: calendar)) - 1
            let ahead = (index - current + 7) % 7
            return today.adding(days: ahead == 0 ? 7 : ahead, calendar: calendar)
        }
        return DueDate(word)
    }
}
