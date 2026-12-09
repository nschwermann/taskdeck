import Foundation

/// Parses a one-line quick add such as `Water the plants every sunday !2 #home`
/// or `Pay rent tomorrow at 9am #proj/home`.
///
/// Tokens, taken anywhere in the line:
/// - `#proj/<slug>` and `#cat/<slug>` set the project and category (by slug).
/// - `#<tag>` adds a free tag.
/// - `!1` to `!3` set the priority.
/// - `@today`, `@tomorrow`, a weekday such as `@fri`, or `@YYYY-MM-DD` set the
///   due date; `@HH:MM` adds a time.
///
/// Phrases, case-insensitive:
/// - A repeat rule starting with `every` or `each` in the server's words:
///   `every day`, `every weekday`, `every sunday`, `every mon and wed`,
///   `every 2 weeks on thu`, `every month on the 10th`, `every year on dec 10`.
///   The first due day is the rule's first day from today, unless the line
///   also names a date.
/// - Dates: `today`, `tomorrow`, `next fri` (the coming one), `dec 24` /
///   `december 24` / `24 dec`, `in 3 days` / `in 2 weeks` / `in a month` (at
///   the end of the line or before another piece).
/// - Times: `at 3pm`, `at 3:30 pm`, `at 15:00`, `at noon`, `by 5pm`.
/// - A bare weekday (`fri`) or time (`3pm`, `15:00`) is easy to mistake for
///   part of a title ("Call Monday Properties"), so it's only taken after
///   `on`, `by`, `due` or `at`, or at the very end of the line (where nothing
///   after it is left in the title).
///
/// `on`, `by`, `due` or `at` just before a phrase goes with it. Only the first
/// date, time and repeat count; a second stays in the title. Anything else is
/// the title, and ``phrases`` says where each recognised piece is, so the
/// field can highlight it.
public struct QuickAdd: Equatable, Sendable {
    public var title: String
    public var projectSlug: String?
    public var categorySlug: String?
    public var tags: [String] = []
    public var priority: Int?
    public var dueDate: DueDate?
    public var dueTime: DueTime?
    /// A repeat rule in the server's spelling, such as `every week on sun`.
    public var recurrence: String?
    /// The recognised pieces of the line, in order.
    public var phrases: [Phrase] = []

    /// What a recognised piece of the line sets.
    public enum Kind: Hashable, Sendable {
        case project, category, tag, priority, date, time, recurrence
    }

    /// A recognised piece of the line, as a range of the text parsed.
    public struct Phrase: Equatable, Sendable {
        public var kind: Kind
        public var range: Range<String.Index>
    }

    public init(_ text: String, today: DueDate, calendar: Calendar = .current) {
        let words = text.split(whereSeparator: \.isWhitespace)
        let lower = words.map { $0.lowercased() }
        var taken = [Bool](repeating: false, count: words.count)
        let parser = Parser(words: lower, today: today, calendar: calendar)
        title = ""

        func wanted() -> Set<Kind> {
            var kinds = Set<Kind>()
            if dueDate == nil { kinds.insert(.date) }
            if dueTime == nil { kinds.insert(.time) }
            if recurrence == nil { kinds.insert(.recurrence) }
            return kinds
        }

        func apply(_ match: Parser.Match) {
            switch match.value {
            case .date(let date): dueDate = date
            case .time(let time): dueTime = time
            case .recurrence(let rule): recurrence = rule
            }
        }

        func take(_ span: Range<Int>, _ kind: Kind) {
            for index in span { taken[index] = true }
            phrases.append(Phrase(kind: kind, range: words[span.lowerBound].startIndex..<words[span.upperBound - 1].endIndex))
        }

        // Tokens and unmistakable phrases, left to right.
        var index = 0
        while index < words.count {
            let word = words[index]
            if word.hasPrefix("#proj/"), let slug = Self.slug(word.dropFirst(6)) {
                projectSlug = slug
                take(index..<index + 1, .project)
            } else if word.hasPrefix("#cat/"), let slug = Self.slug(word.dropFirst(5)) {
                categorySlug = slug
                take(index..<index + 1, .category)
            } else if word.hasPrefix("#"), let tag = Self.slug(word.dropFirst()) {
                if !tags.contains(tag) { tags.append(tag) }
                take(index..<index + 1, .tag)
            } else if word.count == 2, word.hasPrefix("!"), let level = Int(word.dropFirst()), (1...3).contains(level) {
                priority = level
                take(index..<index + 1, .priority)
            } else if word.hasPrefix("@"), let time = DueTime(String(word.dropFirst())) {
                dueTime = time
                take(index..<index + 1, .time)
            } else if word.hasPrefix("@"), let date = parser.atDate(String(lower[index].dropFirst())) {
                dueDate = date
                take(index..<index + 1, .date)
            } else if let match = parser.phrase(at: index, bare: false, wanting: wanted()) {
                apply(match)
                take(index..<match.end, match.kind)
                index = match.end
                continue
            }
            index += 1
        }

        // Bare weekdays and times at the end of the line, right to left.
        for index in words.indices.reversed() where !taken[index] && taken[(index + 1)...].allSatisfy({ $0 }) {
            guard let match = parser.phrase(at: index, bare: true, wanting: wanted()) else { break }
            apply(match)
            take(index..<match.end, match.kind)
        }

        title = words.indices.filter { !taken[$0] }.map { String(words[$0]) }.joined(separator: " ")
        phrases.sort { $0.range.lowerBound < $1.range.lowerBound }
        if dueDate == nil, let recurrence, let rule = RepeatRule(recurrence) {
            dueDate = rule.firstOccurrence(onOrAfter: today)
        }
        // A time alone means today.
        if dueTime != nil && dueDate == nil { dueDate = today }
    }

    /// `text` with the phrases of the given kinds taken out, for a chip's
    /// clear button. `text` must be the line this was parsed from.
    public func text(_ text: String, removing kinds: Set<Kind>) -> String {
        var result = text
        for phrase in phrases.reversed() where kinds.contains(phrase.kind) {
            result.removeSubrange(phrase.range)
        }
        return result.split(whereSeparator: \.isWhitespace).joined(separator: " ")
    }

    private static func slug(_ text: Substring) -> String? {
        let parts = text.split(separator: "-", omittingEmptySubsequences: false)
        let valid = !parts.isEmpty && parts.allSatisfy { part in
            !part.isEmpty && part.allSatisfy { ("a"..."z").contains($0) || ("0"..."9").contains($0) }
        }
        return valid ? String(text) : nil
    }
}

/// Finds the natural-language phrases in a line's lowercased words.
private struct Parser {
    let words: [String]
    let today: DueDate
    let calendar: Calendar

    enum Value {
        case date(DueDate)
        case time(DueTime)
        case recurrence(String)
    }

    struct Match {
        var value: Value
        /// One past the last word of the phrase.
        var end: Int

        var kind: QuickAdd.Kind {
            switch value {
            case .date: .date
            case .time: .time
            case .recurrence: .recurrence
            }
        }
    }

    private static let weekdays = ["sunday", "monday", "tuesday", "wednesday", "thursday", "friday", "saturday"]
    private static let dateLeads: Set<String> = ["on", "by", "due"]
    private static let timeLeads: Set<String> = ["at", "by"]

    /// The word, without trailing punctuation such as a comma.
    private func word(_ index: Int) -> String? {
        guard words.indices.contains(index) else { return nil }
        return String(words[index].reversed().drop { ",.;:!?".contains($0) }.reversed())
    }

    /// A phrase starting at `index`, possibly led by `on`, `by`, `due` or `at`.
    /// `bare` looks only for a lone weekday or time with no lead, which the
    /// caller allows at the end of the line.
    func phrase(at index: Int, bare: Bool, wanting kinds: Set<QuickAdd.Kind>) -> Match? {
        if bare {
            if kinds.contains(.date), let date = weekday(at: index) { return Match(value: .date(date), end: index + 1) }
            if kinds.contains(.time), let (time, end) = time(at: index), end == index + 1 {
                return Match(value: .time(time), end: end)
            }
            return nil
        }
        // A lead word, or `due on` / `due by`.
        let first = word(index) ?? ""
        var start = index
        if first == "due", let next = word(index + 1), Self.dateLeads.contains(next) { start = index + 2 }
        else if Self.dateLeads.contains(first) || Self.timeLeads.contains(first) { start = index + 1 }
        let led = start > index

        if led {
            if kinds.contains(.time), Self.timeLeads.contains(word(start - 1) ?? ""), let (time, end) = time(at: start, led: true) {
                return Match(value: .time(time), end: end)
            }
            if kinds.contains(.date), Self.dateLeads.contains(word(start - 1) ?? "") {
                if let date = weekday(at: start) { return Match(value: .date(date), end: start + 1) }
                if let (date, end) = date(at: start) { return Match(value: .date(date), end: end) }
            }
            return nil
        }
        if kinds.contains(.recurrence), let match = recurrence(at: index) { return match }
        if kinds.contains(.date), let (date, end) = date(at: index) { return Match(value: .date(date), end: end) }
        return nil
    }

    // MARK: - Repeats

    /// The longest run of words from `every` or `each` that reads as a rule.
    private func recurrence(at index: Int) -> Match? {
        guard let first = word(index), first == "every" || first == "each" else { return nil }
        let longest = min(words.count, index + 12)
        for end in stride(from: longest, through: index + 2, by: -1) {
            // Don't swallow a trailing "and" or a comma meant for the title.
            let last = words[end - 1]
            if RepeatRule.fillers.contains(last) || last.hasSuffix(",") { continue }
            let phrase = words[index..<end].joined(separator: " ")
            if let rule = RepeatRule(phrase) { return Match(value: .recurrence(rule.description), end: end) }
        }
        return nil
    }

    // MARK: - Dates

    /// `@today`, `@tomorrow`, `@fri` (any prefix of three letters or more) or
    /// `@YYYY-MM-DD`.
    func atDate(_ word: String) -> DueDate? {
        switch word {
        case "today": return today
        case "tomorrow": return today.adding(days: 1, calendar: calendar)
        default: break
        }
        if word.count >= 3, let index = Self.weekdays.firstIndex(where: { $0.hasPrefix(word) }) {
            return next(weekday: index)
        }
        return DueDate(word)
    }

    /// The next such day (0 is Sunday), never today.
    private func next(weekday: Int) -> DueDate {
        let current = calendar.component(.weekday, from: today.startOfDay(in: calendar)) - 1
        let ahead = (weekday - current + 7) % 7
        return today.adding(days: ahead == 0 ? 7 : ahead, calendar: calendar)
    }

    /// A lone weekday name, such as `fri` or `friday`.
    private func weekday(at index: Int) -> DueDate? {
        // Not a plural such as "mondays", which reads as a habit, not a date.
        guard let word = word(index), let day = RepeatRule.weekday(word),
              !word.hasSuffix("s") || ["tues", "weds", "thurs"].contains(word)
        else { return nil }
        // RepeatRule counts from Monday; `next` from Sunday.
        return next(weekday: (day + 1) % 7)
    }

    /// A date phrase that can't be mistaken for title words.
    private func date(at index: Int) -> (DueDate, Int)? {
        guard let first = word(index) else { return nil }
        switch first {
        case "today": return (today, index + 1)
        case "tomorrow": return (today.adding(days: 1, calendar: calendar), index + 1)
        case "next":
            if let date = weekday(at: index + 1) { return (date, index + 2) }
            return nil
        case "in":
            return relative(at: index + 1)
        default:
            return monthAndDay(at: index)
        }
    }

    /// `3 days`, `2 weeks`, `a month` (after `in`).
    private func relative(at index: Int) -> (DueDate, Int)? {
        guard let count = word(index).flatMap({ ["a": 1, "an": 1, "one": 1][$0] ?? Int($0) }),
              (1...999).contains(count), let unit = word(index + 1)
        else { return nil }
        let component: Calendar.Component
        switch unit {
        case "day", "days": component = .day
        case "week", "weeks": component = .weekOfYear
        case "month", "months": component = .month
        default: return nil
        }
        // Only at the end of the line or before another piece, so "put in 2
        // weeks notice" stays a title.
        if let after = word(index + 2),
           !["at", "by", "every", "each"].contains(after), !"#!@".contains(after.first ?? " ") {
            return nil
        }
        guard let date = calendar.date(byAdding: component, value: count, to: today.startOfDay(in: calendar)) else { return nil }
        return (DueDate(date, calendar: calendar), index + 2)
    }

    /// `dec 24`, `december 24th` or `24 dec`: the next such day, today included.
    private func monthAndDay(at index: Int) -> (DueDate, Int)? {
        guard let first = word(index), let second = word(index + 1),
              let (month, day) = RepeatRule.monthAndDay([first, second])
        else { return nil }
        for year in today.year...(today.year + 8) {
            if let date = DueDate(year: year, month: month, day: day), date >= today { return (date, index + 2) }
        }
        return nil
    }

    // MARK: - Times

    /// `3pm`, `3:30pm`, `3 pm`, `15:00`, and after a lead word also `noon`.
    private func time(at index: Int, led: Bool = false) -> (DueTime, Int)? {
        guard let word = word(index) else { return nil }
        if led, word == "noon" { return (DueTime(hour: 12, minute: 0)!, index + 1) }
        if let time = Self.time(word) { return (time, index + 1) }
        if let suffix = self.word(index + 1), suffix == "am" || suffix == "pm", let time = Self.time(word + suffix) {
            return (time, index + 2)
        }
        return nil
    }

    /// `3pm`, `3:30pm`, `12am` or a 24-hour `15:00` / `9:30`.
    private static func time(_ word: String) -> DueTime? {
        var text = Substring(word)
        var meridiem: String?
        if text.hasSuffix("am") || text.hasSuffix("pm") {
            meridiem = String(text.suffix(2))
            text = text.dropLast(2)
        }
        let parts = text.split(separator: ":", omittingEmptySubsequences: false)
        guard (1...2).contains(parts.count), parts.allSatisfy({ !$0.isEmpty && $0.allSatisfy(\.isASCII) && $0.allSatisfy(\.isNumber) }),
              parts[0].count <= 2, let hour = Int(parts[0])
        else { return nil }
        var minute = 0
        if parts.count == 2 {
            guard parts[1].count == 2, let value = Int(parts[1]) else { return nil }
            minute = value
        }
        if let meridiem {
            guard (1...12).contains(hour) else { return nil }
            return DueTime(hour: hour % 12 + (meridiem == "pm" ? 12 : 0), minute: minute)
        }
        // Without am/pm only `H:MM` / `HH:MM` counts, so a bare number stays text.
        guard parts.count == 2 else { return nil }
        return DueTime(hour: hour, minute: minute)
    }
}
