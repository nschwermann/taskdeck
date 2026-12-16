import Foundation

/// What's on now or about to start, for the menu bar: a meeting, a time block
/// or a task due at a time.
public struct NowNext: Hashable, Sendable {
    public enum State: Hashable, Sendable {
        /// Under way, ending at this time.
        case now(ends: Date)
        /// Starting at this time.
        case soon(starts: Date)
    }

    public var item: TimelineItem
    public var state: State

    /// How far ahead something counts as about to start.
    public static let lookahead: TimeInterval = 15 * 60

    /// What to show at `now`, if anything. A meeting about to start comes
    /// first, since it's the one to join; then a meeting under way; then a
    /// block or task under way; then one about to start.
    public static func pick(agenda: Agenda?, tasks: [TaskItem], now: Date, calendar: Calendar = .current) -> NowNext? {
        let today = DueDate(now, calendar: calendar)
        var spans: [(TimelineItem, Date, Date)] = []
        for event in agenda?.events ?? [] where !event.isAllDay {
            guard let startTime = event.startTime, let endTime = event.endTime else { continue }
            spans.append((.event(event), event.startDate.at(startTime, calendar: calendar), event.endDate.at(endTime, calendar: calendar)))
        }
        for block in agenda?.blocks ?? [] where !block.isDone && block.date == today {
            let start = block.date.at(block.start, calendar: calendar)
            spans.append((.block(block), start, start.addingTimeInterval(Double(block.minutes) * 60)))
        }
        for task in tasks where !task.isDone && task.dueDate == today && task.parentID == nil {
            guard let time = task.dueTime else { continue }
            let start = today.at(time, calendar: calendar)
            spans.append((.task(task), start, start.addingTimeInterval(Double(task.minutes ?? DayTimeline.taskMinutes) * 60)))
        }
        // Blocks for a task stand in for the task.
        let blocked = Set(spans.compactMap { if case .block(let b) = $0.0 { b.taskID } else { nil } })
        spans.removeAll { if case .task(let t) = $0.0 { blocked.contains(t.id) } else { false } }

        let soon = spans.filter { $0.1 > now && $0.1.timeIntervalSince(now) <= lookahead }.sorted { $0.1 < $1.1 }
        let current = spans.filter { $0.1 <= now && now < $0.2 }.sorted { $0.1 > $1.1 }
        func isEvent(_ span: (TimelineItem, Date, Date)) -> Bool { if case .event = span.0 { true } else { false } }

        if let next = soon.first(where: isEvent) { return NowNext(item: next.0, state: .soon(starts: next.1)) }
        if let meeting = current.first(where: isEvent) { return NowNext(item: meeting.0, state: .now(ends: meeting.2)) }
        if let other = current.first { return NowNext(item: other.0, state: .now(ends: other.2)) }
        if let next = soon.first { return NowNext(item: next.0, state: .soon(starts: next.1)) }
        return nil
    }

    /// "in 8 min", "12 min left", "starting now"
    public func countdown(now: Date) -> String {
        switch state {
        case .soon(let starts):
            let minutes = Int((starts.timeIntervalSince(now) / 60).rounded(.up))
            return minutes <= 0 ? "starting now" : "in \(minutes) min"
        case .now(let ends):
            let minutes = Int((ends.timeIntervalSince(now) / 60).rounded(.up))
            if minutes >= 60 { return minutes % 60 == 0 ? "\(minutes / 60) h left" : "\(minutes / 60) h \(minutes % 60) min left" }
            return "\(max(minutes, 1)) min left"
        }
    }
}
