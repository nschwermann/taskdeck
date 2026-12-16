import Foundation

/// Something with a place on a day's hour grid.
public enum TimelineItem: Identifiable, Hashable, Sendable {
    case event(CalendarEvent)
    case block(BlockOccurrence)
    /// A task due at a time, with no time block that day.
    case task(TaskItem)

    public var id: String {
        switch self {
        case .event(let event): "event/\(event.id)"
        case .block(let block): "block/\(block.id)"
        case .task(let task): "task/\(task.id)"
        }
    }

    public var title: String {
        switch self {
        case .event(let event): event.title
        case .block(let block): block.title
        case .task(let task): task.title
        }
    }
}

/// An item placed on a day's grid: its minutes, and which of the side-by-side
/// columns it takes when it overlaps others.
public struct PlacedItem: Identifiable, Hashable, Sendable {
    public var id: String { item.id }
    public var item: TimelineItem
    public var minutes: Range<Int>
    /// Its column, from 0.
    public var column: Int
    /// How many columns its group of overlapping items needs.
    public var columns: Int
}

/// A day's hour grid: all-day things across the top, the rest by time.
public struct DayTimeline: Hashable, Sendable {
    public var day: DueDate
    /// All-day events.
    public var allDay: [CalendarEvent]
    /// Open tasks due that day with no time and no block: the ones still to
    /// fit in.
    public var unscheduled: [TaskItem]
    public var placed: [PlacedItem]

    /// How long a task due at a time shows when it has no length estimate.
    public static let taskMinutes = 30

    public init(day: DueDate, agenda: Agenda?, tasks: [TaskItem]) {
        self.day = day
        let events = agenda?.events.filter { $0.minutes(on: day) != nil } ?? []
        let blocks = agenda?.blocks.filter { $0.date == day } ?? []
        let blocked = Set(blocks.compactMap(\.taskID))
        let due = tasks.filter { !$0.isDone && $0.dueDate == day && $0.parentID == nil && !blocked.contains($0.id) }
        allDay = events.filter(\.isAllDay)
        unscheduled = due.filter { $0.dueTime == nil }.sorted { ($0.priority, $1.position) > ($1.priority, $0.position) }
        var spans: [(TimelineItem, Range<Int>)] = []
        for event in events where !event.isAllDay {
            if let minutes = event.minutes(on: day) { spans.append((.event(event), minutes)) }
        }
        for block in blocks { spans.append((.block(block), block.range)) }
        for task in due {
            guard let time = task.dueTime else { continue }
            let start = time.minuteOfDay
            spans.append((.task(task), start..<min(DueTime.minutesPerDay, start + (task.minutes ?? Self.taskMinutes))))
        }
        placed = Self.lay(out: spans)
    }

    /// Side-by-side columns for overlapping items, the way calendars draw
    /// them: each item takes the first column free at its start, and a group
    /// of items that overlap one another shares one column count.
    static func lay(out spans: [(TimelineItem, Range<Int>)]) -> [PlacedItem] {
        // An item of no length still needs room to be seen.
        let sorted = spans.map { ($0.0, $0.1.isEmpty ? $0.1.lowerBound..<$0.1.lowerBound + 15 : $0.1) }.sorted { a, b in
            if a.1.lowerBound != b.1.lowerBound { return a.1.lowerBound < b.1.lowerBound }
            if a.1.upperBound != b.1.upperBound { return a.1.upperBound > b.1.upperBound }
            return a.0.id < b.0.id
        }
        var result: [PlacedItem] = []
        var group: [PlacedItem] = []
        var groupEnd = Int.min
        /// When each column of the current group frees up.
        var columnEnds: [Int] = []

        func closeGroup() {
            let count = max(1, columnEnds.count)
            result += group.map { var item = $0; item.columns = count; return item }
            group = []
            columnEnds = []
        }

        for (item, minutes) in sorted {
            if minutes.lowerBound >= groupEnd { closeGroup() }
            let column = columnEnds.firstIndex { $0 <= minutes.lowerBound } ?? columnEnds.count
            if column == columnEnds.count { columnEnds.append(minutes.upperBound) } else { columnEnds[column] = minutes.upperBound }
            group.append(PlacedItem(item: item, minutes: minutes, column: column, columns: 1))
            groupEnd = max(groupEnd == Int.min ? minutes.upperBound : groupEnd, minutes.upperBound)
        }
        closeGroup()
        return result
    }
}

extension Snapshot {
    /// The hour grid for each of `count` days from `first`.
    public func timelines(from first: DueDate, count: Int, agenda: Agenda?, calendar: Calendar = .current) -> [DayTimeline] {
        let tasks = scheduledTasks
        return (0..<count).map { DayTimeline(day: first.adding(days: $0, calendar: calendar), agenda: agenda, tasks: tasks) }
    }
}

/// Snaps a minute of the day to a step, keeping it within the day.
public func snap(_ minute: Double, to step: Int = 15, upTo limit: Int = DueTime.minutesPerDay) -> Int {
    let snapped = Int((minute / Double(step)).rounded()) * step
    return min(max(0, snapped), limit)
}
