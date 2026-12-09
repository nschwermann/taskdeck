import Foundation

/// A view of tasks the sidebar offers.
public enum SmartView: Hashable, Sendable, Codable {
    /// Open tasks due today or earlier.
    case today
    /// Open tasks due after today.
    case upcoming
    /// One list, in its own order.
    case list(String)
    /// One project's open tasks, across lists.
    case project(String)
    /// One category's open tasks, across lists.
    case category(String)
}

/// A titled group of tasks in a view, such as "Overdue".
public struct TaskSection: Identifiable, Hashable, Sendable {
    public var id: String
    public var title: String
    public var tasks: [TaskItem]

    public init(id: String, title: String, tasks: [TaskItem]) {
        self.id = id
        self.title = title
        self.tasks = tasks
    }
}

extension Snapshot {
    /// The sections `view` shows, given today's date.
    ///
    /// - Parameter showCompleted: adds a trailing "Completed" section to list,
    ///   project and category views.
    public func sections(
        for view: SmartView,
        today: DueDate,
        showCompleted: Bool = false,
        calendar: Calendar = .current,
        locale: Locale = .current
    ) -> [TaskSection] {
        let open = tasks.values.filter { !$0.isDone }
        var sections: [TaskSection]
        switch view {
        case .today:
            let due = open.filter { $0.dueDate.map { $0 <= today } ?? false }.sorted(by: Self.byDue)
            sections = [
                TaskSection(id: "overdue", title: "Overdue", tasks: due.filter { $0.isOverdue(today: today) }),
                TaskSection(id: "today", title: "Today", tasks: due.filter { $0.dueDate == today }),
            ]
        case .upcoming:
            let byDay = Dictionary(grouping: open.filter { $0.dueDate.map { $0 > today } ?? false }) { $0.dueDate! }
            sections = byDay.keys.sorted().map { day in
                TaskSection(
                    id: day.description,
                    title: Self.dayTitle(day, today: today, calendar: calendar, locale: locale),
                    tasks: byDay[day]!.sorted(by: Self.byDue)
                )
            }
        case .list(let listID):
            sections = [TaskSection(id: "open", title: "", tasks: outline(open.filter { $0.listID == listID }))]
        case .project(let projectID):
            sections = [TaskSection(id: "open", title: "", tasks: open.filter { $0.projectID == projectID }.sorted(by: Self.byDueThenPosition))]
        case .category(let categoryID):
            sections = [TaskSection(id: "open", title: "", tasks: open.filter { $0.categoryID == categoryID }.sorted(by: Self.byDueThenPosition))]
        }
        if showCompleted, let done = completed(in: view), !done.isEmpty {
            sections.append(TaskSection(id: "completed", title: "Completed", tasks: done))
        }
        return sections.filter { !$0.tasks.isEmpty }
    }

    /// How many open tasks are due today or earlier: the Today badge.
    public func dueCount(today: DueDate) -> Int {
        tasks.values.count { !$0.isDone && ($0.dueDate.map { $0 <= today } ?? false) }
    }

    /// How many open tasks `view` holds.
    public func openCount(for view: SmartView) -> Int {
        tasks.values.count { task in
            guard !task.isDone else { return false }
            switch view {
            case .today, .upcoming: return false
            case .list(let id): return task.listID == id
            case .project(let id): return task.projectID == id
            case .category(let id): return task.categoryID == id
            }
        }
    }

    /// Top-level tasks by position, each followed by its subtasks.
    private func outline(_ candidates: [TaskItem]) -> [TaskItem] {
        let children = Dictionary(grouping: candidates.filter { $0.parentID != nil }) { $0.parentID! }
        let ids = Set(candidates.map(\.id))
        // A subtask whose parent is done (so not a candidate) shows at top level.
        let roots = candidates.filter { $0.parentID.map { !ids.contains($0) } ?? true }
        return roots.sorted(by: Self.byPosition).flatMap { root in
            [root] + (children[root.id] ?? []).sorted(by: Self.byPosition)
        }
    }

    private func completed(in view: SmartView) -> [TaskItem]? {
        let done = tasks.values.filter(\.isDone)
        let matching: [TaskItem]
        switch view {
        case .today, .upcoming: return nil
        case .list(let id): matching = done.filter { $0.listID == id }
        case .project(let id): matching = done.filter { $0.projectID == id }
        case .category(let id): matching = done.filter { $0.categoryID == id }
        }
        return matching.sorted { ($0.completedAt ?? .distantPast) > ($1.completedAt ?? .distantPast) }
    }

    static func byPosition(_ a: TaskItem, _ b: TaskItem) -> Bool {
        (a.position, a.id) < (b.position, b.id)
    }

    /// Earliest due first; a set time before none; then higher priority.
    static func byDue(_ a: TaskItem, _ b: TaskItem) -> Bool {
        if a.dueDate != b.dueDate { return (a.dueDate ?? .distant) < (b.dueDate ?? .distant) }
        if a.dueTime != b.dueTime { return (a.dueTime ?? .endOfDay) < (b.dueTime ?? .endOfDay) }
        if a.priority != b.priority { return a.priority > b.priority }
        return byPosition(a, b)
    }

    static func byDueThenPosition(_ a: TaskItem, _ b: TaskItem) -> Bool {
        if (a.dueDate == nil) != (b.dueDate == nil) { return a.dueDate != nil }
        return a.dueDate == nil ? byPosition(a, b) : byDue(a, b)
    }

    static func dayTitle(_ day: DueDate, today: DueDate, calendar: Calendar, locale: Locale) -> String {
        if day == today.adding(days: 1, calendar: calendar) { return "Tomorrow" }
        var style = Date.FormatStyle(date: .abbreviated, time: .omitted, locale: locale, calendar: calendar, timeZone: calendar.timeZone)
        style = day.year == today.year ? style.weekday(.wide).month(.abbreviated).day() : style.weekday(.abbreviated)
        return day.startOfDay(in: calendar).formatted(style)
    }
}

extension DueDate {
    fileprivate static let distant = DueDate(year: 9999, month: 12, day: 31)!
}

extension DueTime {
    fileprivate static let endOfDay = DueTime(hour: 23, minute: 59)!
}
