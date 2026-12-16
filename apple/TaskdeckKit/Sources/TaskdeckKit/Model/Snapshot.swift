import Foundation

/// Everything the server has sent since the cursor: rows written and ids deleted.
public struct ChangeSet: Sendable, Equatable {
    public var cursor: Int64
    public var lists: [TaskList] = []
    public var tasks: [TaskItem] = []
    public var projects: [Project] = []
    public var categories: [Category] = []
    /// Ids of rows deleted since the cursor. Ids are UUIDs, unique across kinds.
    public var deleted: Set<String> = []

    public init(cursor: Int64) {
        self.cursor = cursor
    }
}

/// The app's full local copy of the server's data, and the cursor it is current to.
///
/// Opening the app shows the saved snapshot at once; a pull of
/// `GET /v1/changes?since=cursor` then brings it up to date.
public struct Snapshot: Codable, Sendable, Equatable {
    public var cursor: Int64 = 0
    public var lists: [String: TaskList] = [:]
    public var tasks: [String: TaskItem] = [:]
    public var projects: [String: Project] = [:]
    public var categories: [String: Category] = [:]

    public init() {}

    /// Applies a pull. Rows in `keeping` (tasks with a write still in flight)
    /// are left alone; the write's own response settles them.
    public mutating func apply(_ changes: ChangeSet, keeping pending: Set<String> = []) {
        for list in changes.lists { lists[list.id] = list }
        for task in changes.tasks where !pending.contains(task.id) { tasks[task.id] = task }
        for project in changes.projects { projects[project.id] = project }
        for category in changes.categories { categories[category.id] = category }
        for id in changes.deleted where !pending.contains(id) {
            lists[id] = nil
            tasks[id] = nil
            projects[id] = nil
            categories[id] = nil
        }
        cursor = max(cursor, changes.cursor)
    }

    /// Ordinary lists (not templates) in display order.
    public var sortedLists: [TaskList] {
        lists.values.filter { !$0.isTemplate }.sorted { ($0.position, $0.id) < ($1.position, $1.id) }
    }

    /// Templates and routines in display order.
    public var sortedTemplates: [TaskList] {
        lists.values.filter(\.isTemplate).sorted { ($0.position, $0.id) < ($1.position, $1.id) }
    }

    /// True for a task in a template, which is an outline to copy, never due itself.
    public func isTemplated(_ task: TaskItem) -> Bool {
        lists[task.listID]?.isTemplate ?? false
    }

    /// Every task outside templates: the ones that can be due, show by date
    /// and remind.
    public var scheduledTasks: [TaskItem] {
        tasks.values.filter { !isTemplated($0) }
    }

    /// Unarchived projects, by name.
    public var activeProjects: [Project] {
        projects.values.filter { !$0.archived }.sorted { $0.name.localizedStandardCompare($1.name) == .orderedAscending }
    }

    /// Categories, by name.
    public var sortedCategories: [Category] {
        categories.values.sorted { $0.name.localizedStandardCompare($1.name) == .orderedAscending }
    }

    /// The open subtasks of `taskID`, in order.
    public func subtasks(of taskID: String, includeDone: Bool = false) -> [TaskItem] {
        tasks.values
            .filter { $0.parentID == taskID && (includeDone || !$0.isDone) }
            .sorted { ($0.position, $0.id) < ($1.position, $1.id) }
    }
}
