import Foundation

/// A colour from the server's fixed palette. Apps map each to a system colour,
/// so labels follow dark mode and accessibility settings.
public enum LabelColor: String, CaseIterable, Codable, Hashable, Sendable {
    case red, orange, yellow, green, mint, teal, cyan, blue, indigo, purple, pink, brown, gray
}

/// A named list of tasks, such as "Inbox", or a template: an outline of
/// tasks to copy onto a day. A template with a repeat rule is a routine,
/// which the server copies by itself on each day the rule names.
public struct TaskList: Identifiable, Hashable, Codable, Sendable {
    public var id: String
    public var name: String
    public var position: Int64
    /// True for a template, whose tasks are never due themselves.
    public var isTemplate: Bool
    /// A routine's repeat rule, such as `every weekday`.
    public var recurrence: String?
    /// When a routine's run lays out its time blocks.
    public var startTime: DueTime?
    /// The next day a routine runs, worked out by the server.
    public var nextRun: DueDate?

    public init(
        id: String, name: String, position: Int64, isTemplate: Bool = false, recurrence: String? = nil,
        startTime: DueTime? = nil, nextRun: DueDate? = nil
    ) {
        self.id = id
        self.name = name
        self.position = position
        self.isTemplate = isTemplate
        self.recurrence = recurrence
        self.startTime = startTime
        self.nextRun = nextRun
    }

    private enum CodingKeys: String, CodingKey {
        case id, name, position, isTemplate, recurrence, startTime, nextRun
    }

    // A copy saved before templates has no template fields.
    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        id = try container.decode(String.self, forKey: .id)
        name = try container.decode(String.self, forKey: .name)
        position = try container.decode(Int64.self, forKey: .position)
        isTemplate = try container.decodeIfPresent(Bool.self, forKey: .isTemplate) ?? false
        recurrence = try container.decodeIfPresent(String.self, forKey: .recurrence)
        startTime = try container.decodeIfPresent(DueTime.self, forKey: .startTime)
        nextRun = try container.decodeIfPresent(DueDate.self, forKey: .nextRun)
    }
}

/// A project a task can belong to, such as a codebase or a client.
public struct Project: Identifiable, Hashable, Codable, Sendable {
    public var id: String
    public var slug: String
    public var name: String
    public var color: LabelColor
    public var archived: Bool

    public init(id: String, slug: String, name: String, color: LabelColor = .gray, archived: Bool = false) {
        self.id = id
        self.slug = slug
        self.name = name
        self.color = color
        self.archived = archived
    }
}

/// A category a task can belong to, such as `admin` or `health`.
public struct Category: Identifiable, Hashable, Codable, Sendable {
    public var id: String
    public var slug: String
    public var name: String
    public var color: LabelColor

    public init(id: String, slug: String, name: String, color: LabelColor = .gray) {
        self.id = id
        self.slug = slug
        self.name = name
        self.color = color
    }
}

/// A task. Subtasks are tasks with a `parentID`, nested one level deep.
public struct TaskItem: Identifiable, Hashable, Codable, Sendable {
    public var id: String
    public var listID: String
    public var parentID: String?
    public var title: String
    public var notes: String
    public var isDone: Bool
    public var dueDate: DueDate?
    /// Only meaningful with a `dueDate`.
    public var dueTime: DueTime?
    public var remindAt: Date?
    /// Minutes before the due time that the reminder goes off (0 is at the due
    /// time). While set, `remindAt` follows the due date and time; `nil` for a
    /// fixed reminder or none.
    public var remindBefore: Int?
    /// 0 (none) to 3 (high).
    public var priority: Int
    public var categoryID: String?
    public var projectID: String?
    public var tags: [String]
    /// The repeat rule in the server's spelling, such as `every week on thu`.
    /// Completing a repeating task moves it to its next date instead of
    /// closing it.
    public var recurrence: String?
    /// The occurrence after the current one, worked out by the server; `nil`
    /// for rules counted from completion.
    public var nextDueDate: DueDate?
    /// How long it should take, in minutes, when estimated.
    public var minutes: Int?
    /// The routine whose run made this copy, if one did.
    public var routineID: String?
    /// Sort key among siblings, assigned by the server; lower comes first.
    public var position: Int64
    public var completedAt: Date?
    /// The name of the token that created the task, such as `mac` or `claude`.
    public var createdBy: String
    public var createdAt: Date
    public var updatedAt: Date
    /// The server's change counter at the task's last write.
    public var rev: Int64

    public init(
        id: String, listID: String, parentID: String? = nil, title: String, notes: String = "",
        isDone: Bool = false, dueDate: DueDate? = nil, dueTime: DueTime? = nil, remindAt: Date? = nil,
        remindBefore: Int? = nil, priority: Int = 0, categoryID: String? = nil, projectID: String? = nil, tags: [String] = [],
        recurrence: String? = nil, nextDueDate: DueDate? = nil, minutes: Int? = nil, routineID: String? = nil, position: Int64 = 0, completedAt: Date? = nil, createdBy: String = "",
        createdAt: Date = .now, updatedAt: Date = .now, rev: Int64 = 0
    ) {
        self.id = id
        self.listID = listID
        self.parentID = parentID
        self.title = title
        self.notes = notes
        self.isDone = isDone
        self.dueDate = dueDate
        self.dueTime = dueTime
        self.remindAt = remindAt
        self.remindBefore = remindBefore
        self.priority = priority
        self.categoryID = categoryID
        self.projectID = projectID
        self.tags = tags
        self.recurrence = recurrence
        self.nextDueDate = nextDueDate
        self.minutes = minutes
        self.routineID = routineID
        self.position = position
        self.completedAt = completedAt
        self.createdBy = createdBy
        self.createdAt = createdAt
        self.updatedAt = updatedAt
        self.rev = rev
    }

    /// Moves a relative reminder to match the due date and time, the way the
    /// server will. Without a due time the reminder goes.
    public mutating func followDueTime(calendar: Calendar = .current) {
        guard let minutes = remindBefore else { return }
        guard let dueDate, let dueTime else {
            remindBefore = nil
            remindAt = nil
            return
        }
        remindAt = dueDate.at(dueTime, calendar: calendar).addingTimeInterval(-Double(minutes) * 60)
    }

    /// True when the task is open and due before `today`.
    public func isOverdue(today: DueDate) -> Bool {
        guard !isDone, let dueDate else { return false }
        return dueDate < today
    }
}

/// What a new task starts with. The server assigns the id and position.
public struct TaskDraft: Hashable, Sendable {
    public var title: String
    public var notes: String = ""
    public var listID: String?
    public var parentID: String?
    public var dueDate: DueDate?
    public var dueTime: DueTime?
    public var remindAt: Date?
    public var priority: Int = 0
    public var categoryID: String?
    public var projectID: String?
    public var tags: [String] = []
    /// A repeat rule; the server starts the series on its first day.
    public var recurrence: String?
    /// How long it should take, in minutes.
    public var minutes: Int?

    public init(title: String, listID: String? = nil) {
        self.title = title
        self.listID = listID
    }
}
