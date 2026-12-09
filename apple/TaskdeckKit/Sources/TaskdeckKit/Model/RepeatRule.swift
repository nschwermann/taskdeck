import Foundation

/// A repeat rule read the way the server reads it
/// (`crates/taskdeck-core/src/recurrence.rs`), so quick add can recognise a
/// typed phrase such as "every mon and wed", send the server's own spelling of
/// it, and pick the first due day. The server stays the authority on every
/// later date; `api/recurrence-vectors.json` checks both sides agree.
public struct RepeatRule: Equatable, Sendable, CustomStringConvertible {
    /// Which day of a month.
    enum MonthDay: Equatable, Sendable {
        /// 1–31, cut to the month's length.
        case day(Int)
        case last
        /// The nth weekday (1–4, or -1 for the last); weekday 0 is Monday.
        case nth(Int, Int)
    }

    enum Freq: Equatable, Sendable {
        case day
        /// Weekdays 0 (Monday) to 6 (Sunday); empty until anchored.
        case week(Set<Int>)
        /// Monday to Friday.
        case weekday
        case month(MonthDay?)
        /// A month (1–12) and day; nil until anchored.
        case year(month: Int, day: Int)
        case yearUnanchored
    }

    var interval: Int
    var freq: Freq
    var afterDone: Bool
    var until: DueDate?

    /// Reads a rule, or nil if the server would reject it.
    public init?(_ text: String) {
        guard text.utf8.count <= 120 else { return nil }
        var words = text.lowercased().replacingOccurrences(of: ",", with: " ")
            .split(whereSeparator: \.isWhitespace)
            .map(String.init)
            .filter { !Self.fillers.contains($0) }
        guard !words.isEmpty else { return nil }

        // `until YYYY-MM-DD` comes last.
        if let at = words.firstIndex(of: "until") {
            guard words.count == at + 2, let date = DueDate(words[at + 1]) else { return nil }
            until = date
            words.removeSubrange(at...)
        }
        // `after done` comes before it.
        afterDone = false
        if words.count >= 2, words[words.count - 2] == "after",
           ["done", "completion", "completed", "completing"].contains(words[words.count - 1]) {
            afterDone = true
            words.removeLast(2)
        }
        guard let (interval, freq) = Self.schedule(Self.alias(words) ?? words) else { return nil }
        let anchored = switch freq {
        case .week(let days): !days.isEmpty
        case .month(let day): day != nil
        case .year: true
        case .day, .weekday, .yearUnanchored: false
        }
        if afterDone && (anchored || freq == .weekday) { return nil }
        self.interval = interval
        self.freq = freq
    }

    /// The server's canonical spelling, such as `every 2 weeks on mon,thu`.
    public var description: String {
        let unit = switch freq {
        case .day: "day"
        case .week: "week"
        case .weekday: "weekday"
        case .month: "month"
        case .year, .yearUnanchored: "year"
        }
        var text = interval == 1 ? "every \(unit)" : "every \(interval) \(unit)s"
        switch freq {
        case .week(let days) where !days.isEmpty:
            text += " on " + days.sorted().map { Self.dayNames[$0] }.joined(separator: ",")
        case .month(.day(let day)?): text += " on day \(day)"
        case .month(.last?): text += " on last day"
        case .month(.nth(let n, let weekday)?):
            let nth = (1...4).contains(n) ? ["1st", "2nd", "3rd", "4th"][n - 1] : "last"
            text += " on \(nth) \(Self.dayNames[weekday])"
        case .year(let month, let day): text += " on \(Self.monthNames[month - 1]) \(day)"
        default: break
        }
        if afterDone { text += " after done" }
        if let until { text += " until \(until)" }
        return text
    }

    /// The rule's first day on or after `start`. A rule that names no days
    /// (`every week`, `every 3 days`) starts on `start` itself.
    public func firstOccurrence(onOrAfter start: DueDate) -> DueDate {
        let calendar = Self.calendar
        switch freq {
        case .weekday:
            return (0..<7).lazy.map { start.adding(days: $0, calendar: calendar) }
                .first { Self.weekday(of: $0) < 5 } ?? start
        case .week(let days) where !days.isEmpty:
            return (0..<7).lazy.map { start.adding(days: $0, calendar: calendar) }
                .first { days.contains(Self.weekday(of: $0)) } ?? start
        case .month(let day?):
            for ahead in 0..<3 {
                let (year, month) = Self.month(start, plus: ahead)
                if let date = Self.resolve(day, year: year, month: month), date >= start { return date }
            }
            return start
        case .year(let month, let day):
            for year in start.year...(start.year + 1) {
                if let date = Self.resolve(.day(day), year: year, month: month), date >= start { return date }
            }
            return start
        default:
            return start
        }
    }

    // MARK: - Reading

    static let fillers: Set<String> = ["and", "the", "&"]
    static let dayNames = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"]
    static let monthNames = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"]
    static let fullMonths = ["january", "february", "march", "april", "may", "june", "july",
                             "august", "september", "october", "november", "december"]

    private static func alias(_ words: [String]) -> [String]? {
        switch words {
        case ["daily"]: ["every", "day"]
        case ["weekly"]: ["every", "week"]
        case ["monthly"]: ["every", "month"]
        case ["yearly"], ["annually"]: ["every", "year"]
        case ["weekdays"]: ["every", "weekday"]
        case ["fortnightly"], ["biweekly"]: ["every", "2", "weeks"]
        default: nil
        }
    }

    private static func schedule(_ words: [String]) -> (Int, Freq)? {
        guard let first = words.first, first == "every" || first == "each" else { return nil }
        var rest = Array(words.dropFirst())
        var interval = 1
        if rest.first == "other" {
            interval = 2
            rest.removeFirst()
        } else if let number = rest.first, number.allSatisfy({ $0.isASCII && $0.isNumber }) {
            guard let value = Int(number), (1...999).contains(value) else { return nil }
            interval = value
            rest.removeFirst()
        }
        guard let unit = rest.first else { return nil }
        let tail = Array(rest.dropFirst())
        switch unit {
        case "day", "days":
            return tail.isEmpty ? (interval, .day) : nil
        case "weekday", "weekdays":
            return interval == 1 && tail.isEmpty ? (1, .weekday) : nil
        case "week", "weeks":
            guard let on = on(tail) else { return nil }
            if on.isEmpty { return (interval, .week([])) }
            guard let days = weekdaySet(on) else { return nil }
            return (interval, .week(days))
        case "month", "months":
            guard let on = on(tail) else { return nil }
            if on.isEmpty { return (interval, .month(nil)) }
            guard let day = monthDay(on) else { return nil }
            return (interval, .month(day))
        case "year", "years":
            guard let on = on(tail) else { return nil }
            if on.isEmpty { return (interval, .yearUnanchored) }
            guard let (month, day) = monthAndDay(on) else { return nil }
            return (interval, .year(month: month, day: day))
        default:
            // `every monday and wednesday`: weekly on those days.
            guard weekday(unit) != nil, let days = weekdaySet(rest) else { return nil }
            return (interval, .week(days))
        }
    }

    /// The words after `on`: empty when there's no `on`, nil when the rest
    /// isn't `on …`.
    private static func on(_ tail: [String]) -> [String]? {
        if tail.isEmpty { return [] }
        guard tail.count >= 2, tail[0] == "on" else { return nil }
        return Array(tail.dropFirst())
    }

    /// A weekday name, 0 for Monday; a trailing plural `s` is allowed.
    static func weekday(_ word: String) -> Int? {
        var word = word
        if word.hasSuffix("s"), word.count > 3 { word.removeLast() }
        return switch word {
        case "mon", "monday": 0
        case "tue", "tues", "tuesday": 1
        case "wed", "weds", "wednesday": 2
        case "thu", "thur", "thurs", "thursday": 3
        case "fri", "friday": 4
        case "sat", "saturday": 5
        case "sun", "sunday": 6
        default: nil
        }
    }

    private static func weekdaySet(_ words: [String]) -> Set<Int>? {
        var days = Set<Int>()
        for word in words {
            guard let day = weekday(word) else { return nil }
            days.insert(day)
        }
        return days
    }

    private static func ordinal(_ word: String) -> Int? {
        switch word {
        case "1st", "first": 1
        case "2nd", "second": 2
        case "3rd", "third": 3
        case "4th", "fourth": 4
        case "last": -1
        default: nil
        }
    }

    /// A day number such as `15`, `15th` or `1st`.
    static func dayNumber(_ word: String) -> Int? {
        let digits = String(word.reversed().drop { $0.isASCII && $0.isLetter }.reversed())
        let suffix = word.dropFirst(digits.count)
        guard ["", "st", "nd", "rd", "th"].contains(suffix), let day = Int(digits), (1...31).contains(day) else { return nil }
        return day
    }

    /// A month name or a prefix of one at least three letters long.
    static func monthName(_ word: String) -> Int? {
        guard word.count >= 3, let index = fullMonths.firstIndex(where: { $0.hasPrefix(word) }) else { return nil }
        return index + 1
    }

    private static func monthDay(_ words: [String]) -> MonthDay? {
        switch words.count {
        case 1:
            return dayNumber(words[0]).map { .day($0) }
        case 2:
            if words[0] == "day", let day = dayNumber(words[1]) { return .day(day) }
            if words == ["last", "day"] { return .last }
            if let nth = ordinal(words[0]), let day = weekday(words[1]) { return .nth(nth, day) }
            return nil
        default:
            return nil
        }
    }

    /// `dec 24` or `24 dec`, checked against a leap year.
    static func monthAndDay(_ words: [String]) -> (Int, Int)? {
        guard words.count == 2 else { return nil }
        let pair: (Int?, Int?) = if let month = monthName(words[0]) {
            (month, dayNumber(words[1]))
        } else {
            (monthName(words[1]), dayNumber(words[0]))
        }
        guard let month = pair.0, let day = pair.1, DueDate(year: 2024, month: month, day: day) != nil else { return nil }
        return (month, day)
    }

    // MARK: - Dates

    /// Rule dates are plain calendar days, so any fixed zone will do.
    static let calendar: Calendar = {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: "UTC")!
        return calendar
    }()

    /// 0 for Monday through 6 for Sunday.
    static func weekday(of date: DueDate) -> Int {
        (calendar.component(.weekday, from: date.startOfDay(in: calendar)) + 5) % 7
    }

    private static func month(_ date: DueDate, plus months: Int) -> (Int, Int) {
        let index = date.year * 12 + date.month - 1 + months
        return (index / 12, index % 12 + 1)
    }

    private static func daysIn(year: Int, month: Int) -> Int {
        (28...31).last { DueDate(year: year, month: month, day: $0) != nil } ?? 28
    }

    private static func resolve(_ day: MonthDay, year: Int, month: Int) -> DueDate? {
        let length = daysIn(year: year, month: month)
        switch day {
        case .day(let day):
            return DueDate(year: year, month: month, day: min(day, length))
        case .last:
            return DueDate(year: year, month: month, day: length)
        case .nth(let n, let weekday):
            guard let first = DueDate(year: year, month: month, day: 1) else { return nil }
            if n > 0 {
                let offset = (weekday - Self.weekday(of: first) + 7) % 7
                return DueDate(year: year, month: month, day: 1 + offset + 7 * (n - 1))
            }
            guard let last = DueDate(year: year, month: month, day: length) else { return nil }
            let back = (Self.weekday(of: last) - weekday + 7) % 7
            return DueDate(year: year, month: month, day: length - back)
        }
    }
}
