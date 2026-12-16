import Foundation

/// An event on one of the person's Google calendars.
public struct CalendarEvent: Identifiable, Hashable, Sendable {
    /// Unique across calendars: an event can be on more than one of them.
    public var id: String { "\(calendarID)/\(eventID)" }
    /// Google's id for the event.
    public var eventID: String
    public var calendarID: String
    public var calendarName: String
    /// The calendar's colour, as `#rrggbb`.
    public var color: String?
    public var title: String
    public var startDate: DueDate
    /// `nil` for an all-day event.
    public var startTime: DueTime?
    /// For an all-day event, its last day.
    public var endDate: DueDate
    public var endTime: DueTime?
    /// Whether it shows the person as busy.
    public var isBusy: Bool
    /// The event in Google Calendar on the web.
    public var link: URL?
    /// The video call to join it by, when it has one.
    public var joinURL: URL?
    /// Where it is: a place, or sometimes a link.
    public var location: String?
    /// The event's description, as plain text.
    public var details: String?
    /// Who's invited, the organiser first.
    public var attendees: [Attendee]

    /// Someone invited to an event.
    public struct Attendee: Hashable, Sendable, Identifiable {
        public enum Response: String, Sendable {
            case accepted, declined, tentative, needsAction
        }

        public var id: String { email ?? name ?? "" }
        public var name: String?
        public var email: String?
        public var response: Response
        public var isSelf: Bool
        public var isOrganizer: Bool

        public init(name: String?, email: String?, response: Response, isSelf: Bool = false, isOrganizer: Bool = false) {
            self.name = name
            self.email = email
            self.response = response
            self.isSelf = isSelf
            self.isOrganizer = isOrganizer
        }

        /// Their name, else their address.
        public var displayName: String { name ?? email ?? "Someone" }
    }

    public init(
        eventID: String, calendarID: String = "me", calendarName: String = "", color: String? = nil, title: String,
        startDate: DueDate, startTime: DueTime? = nil, endDate: DueDate? = nil, endTime: DueTime? = nil,
        isBusy: Bool = true, link: URL? = nil, joinURL: URL? = nil,
        location: String? = nil, details: String? = nil, attendees: [Attendee] = []
    ) {
        self.location = location
        self.details = details
        self.attendees = attendees
        self.eventID = eventID
        self.calendarID = calendarID
        self.calendarName = calendarName
        self.color = color
        self.title = title
        self.startDate = startDate
        self.startTime = startTime
        self.endDate = endDate ?? startDate
        self.endTime = endTime
        self.isBusy = isBusy
        self.link = link
        self.joinURL = joinURL
    }

    public var isAllDay: Bool { startTime == nil }

    /// The minutes of `day` it covers, counted from midnight; `nil` if it
    /// isn't on that day. An event that ends at midnight isn't on the next day.
    public func minutes(on day: DueDate) -> Range<Int>? {
        guard startDate <= day, day <= endDate else { return nil }
        guard let startTime, let endTime else { return 0..<DueTime.minutesPerDay }
        let start = startDate == day ? startTime.minuteOfDay : 0
        let end = endDate == day ? endTime.minuteOfDay : DueTime.minutesPerDay
        if startDate < day && end == 0 { return nil }
        return start..<max(start, end)
    }
}

/// One day of a time block: time set aside to work on a task, or on its own.
public struct BlockOccurrence: Identifiable, Hashable, Sendable {
    public var id: String { "\(blockID)/\(date)" }
    public var blockID: String
    public var date: DueDate
    public var start: DueTime
    /// How long it lasts. A block ends by midnight.
    public var minutes: Int
    /// The block's title, or else its task's.
    public var title: String
    public var taskID: String?
    /// Whether its task is done.
    public var isDone: Bool
    /// Whether the time shows as busy in Google Calendar.
    public var isProtected: Bool
    public var repeats: Bool
    /// The ids of busy calendar events that overlap it.
    public var clashes: [String]

    public init(
        blockID: String, date: DueDate, start: DueTime, minutes: Int, title: String, taskID: String? = nil,
        isDone: Bool = false, isProtected: Bool = false, repeats: Bool = false, clashes: [String] = []
    ) {
        self.blockID = blockID
        self.date = date
        self.start = start
        self.minutes = minutes
        self.title = title
        self.taskID = taskID
        self.isDone = isDone
        self.isProtected = isProtected
        self.repeats = repeats
        self.clashes = clashes
    }

    /// The minutes of the day it covers, counted from midnight.
    public var range: Range<Int> { start.minuteOfDay..<start.minuteOfDay + minutes }
}

/// A time block as the server stores it: a repeating one once, from its first day.
public struct TimeBlock: Identifiable, Hashable, Sendable {
    public var id: String
    public var draft: BlockDraft

    public init(id: String, draft: BlockDraft) {
        self.id = id
        self.draft = draft
    }
}

/// What a time block holds, as the editor edits it.
public struct BlockDraft: Hashable, Sendable {
    /// The task it's for, or `nil` for a block on its own, which needs a title.
    public var taskID: String?
    public var title: String
    /// The day, or a repeating block's first day.
    public var date: DueDate
    public var start: DueTime
    public var minutes: Int
    /// Whether the time is protected; `nil` follows the task's priority.
    public var isProtected: Bool?
    /// A repeat rule, such as `every weekday`.
    public var recurrence: String?

    public init(
        taskID: String? = nil, title: String = "", date: DueDate, start: DueTime, minutes: Int = 60,
        isProtected: Bool? = nil, recurrence: String? = nil
    ) {
        self.taskID = taskID
        self.title = title
        self.date = date
        self.start = start
        self.minutes = minutes
        self.isProtected = isProtected
        self.recurrence = recurrence
    }

    /// Why this can't be saved, or `nil` when it can.
    public var problem: String? {
        if taskID == nil && title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { return "Give the block a title." }
        if start.minuteOfDay + minutes > DueTime.minutesPerDay { return "A block has to end by midnight." }
        return nil
    }
}

/// The time blocks and calendar events for a run of days.
public struct Agenda: Hashable, Sendable {
    public var blocks: [BlockOccurrence]
    public var events: [CalendarEvent]
    /// Why the events are missing, when Google couldn't be read.
    public var calendarError: String?

    public init(blocks: [BlockOccurrence] = [], events: [CalendarEvent] = [], calendarError: String? = nil) {
        self.blocks = blocks
        self.events = events
        self.calendarError = calendarError
    }

    /// The events and blocks of one day: all-day events, then by start.
    public func schedule(on day: DueDate) -> [ScheduleItem] {
        let events = events.compactMap { event in event.minutes(on: day).map { (ScheduleItem.event(event), event.isAllDay, $0) } }
        let blocks = blocks.filter { $0.date == day }.map { (ScheduleItem.block($0), false, $0.range) }
        return (events + blocks).sorted { a, b in
            if a.1 != b.1 { return a.1 }
            if a.2.lowerBound != b.2.lowerBound { return a.2.lowerBound < b.2.lowerBound }
            if a.2.upperBound != b.2.upperBound { return a.2.upperBound < b.2.upperBound }
            return a.0.title < b.0.title
        }.map(\.0)
    }

    /// The first time on `day` with `minutes` free, trying each quarter hour
    /// of the working day (9:00 to 18:00) from `earliest`. With no such gap,
    /// the first time it tried. All-day events don't count: they're often
    /// birthdays and holidays.
    public func freeStart(on day: DueDate, minutes: Int, earliest: DueTime? = nil) -> DueTime {
        let taken = events.filter { $0.isBusy && !$0.isAllDay }.compactMap { $0.minutes(on: day) }
            + blocks.filter { $0.date == day && !$0.isDone }.map(\.range)
        let opening = 9 * 60, closing = 18 * 60
        let wanted = max(opening, earliest.map { ($0.minuteOfDay + 14) / 15 * 15 } ?? opening)
        let first = min(wanted, max(0, DueTime.minutesPerDay - max(minutes, 15)) / 15 * 15)
        let free = stride(from: first, through: max(first, closing - minutes), by: 15).first { start in
            !taken.contains { $0.overlaps(start..<start + minutes) }
        }
        return DueTime(minuteOfDay: free ?? first)!
    }
}

/// A line of a day's schedule.
public enum ScheduleItem: Identifiable, Hashable, Sendable {
    case event(CalendarEvent)
    case block(BlockOccurrence)

    public var id: String {
        switch self {
        case .event(let event): "event/\(event.id)"
        case .block(let block): "block/\(block.id)"
        }
    }

    public var title: String {
        switch self {
        case .event(let event): event.title
        case .block(let block): block.title
        }
    }
}

/// One day: its schedule, and the open tasks due.
public struct DayPlan: Identifiable, Hashable, Sendable {
    public var id: DueDate { day }
    public var day: DueDate
    public var schedule: [ScheduleItem]
    public var tasks: [TaskItem]
}

extension Snapshot {
    /// A plan for each of `count` days from `first`, empty days included.
    public func dayPlans(from first: DueDate, count: Int, agenda: Agenda?, calendar: Calendar = .current) -> [DayPlan] {
        let due = Dictionary(grouping: scheduledTasks.filter { !$0.isDone && $0.dueDate != nil }) { $0.dueDate! }
        return (0..<count).map { offset in
            let day = first.adding(days: offset, calendar: calendar)
            return DayPlan(day: day, schedule: agenda?.schedule(on: day) ?? [], tasks: (due[day] ?? []).sorted(by: Self.byDue))
        }
    }

    /// Open tasks due before `today`, oldest first.
    public func overdue(today: DueDate) -> [TaskItem] {
        scheduledTasks.filter { $0.isOverdue(today: today) }.sorted(by: Self.byDue)
    }

    /// Open tasks due on `day` or after, soonest first.
    public func due(from day: DueDate) -> [TaskItem] {
        scheduledTasks.filter { !$0.isDone && ($0.dueDate.map { $0 >= day } ?? false) }.sorted(by: Self.byDue)
    }
}

extension DueTime {
    public static let minutesPerDay = 24 * 60

    /// Minutes since midnight.
    public var minuteOfDay: Int { hour * 60 + minute }

    /// The time `minuteOfDay` minutes after midnight, wrapping at the end of the day.
    public init?(minuteOfDay: Int) {
        guard minuteOfDay >= 0 else { return nil }
        let minute = minuteOfDay % Self.minutesPerDay
        self.init(hour: minute / 60, minute: minute % 60)
    }
}
