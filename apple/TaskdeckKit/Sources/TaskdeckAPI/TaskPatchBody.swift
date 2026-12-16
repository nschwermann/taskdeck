import Foundation

/// One field of a partial update: replace the value, or clear it.
///
/// A field left as `nil` in ``TaskPatchBody`` is not sent, so the server leaves
/// it alone; `.clear` sends an explicit `null`.
public enum PatchField<Value: Codable & Hashable & Sendable>: Hashable, Sendable {
    /// Send `null`, clearing the field.
    case clear
    /// Send this value.
    case set(Value)
}

/// The body of `PATCH /v1/tasks/{id}`, used in place of the generated
/// `Components.Schemas.TaskPatch` (see `openapi-generator-config.yaml`).
///
/// The server distinguishes an absent field (leave it alone) from `null`
/// (clear it). Generated structs encode `nil` as absent, so they can't clear.
public struct TaskPatchBody: Codable, Hashable, Sendable {
    public var title: String?
    public var notes: String?
    public var dueDate: PatchField<String>?
    public var dueTime: PatchField<String>?
    public var remindAt: PatchField<Date>?
    public var remindBefore: PatchField<Int>?
    /// The length estimate in minutes.
    public var minutes: PatchField<Int>?
    public var priority: Int32?
    public var categoryId: PatchField<String>?
    public var projectId: PatchField<String>?
    public var tags: [String]?
    public var recurrence: PatchField<String>?

    public init(
        title: String? = nil,
        notes: String? = nil,
        dueDate: PatchField<String>? = nil,
        dueTime: PatchField<String>? = nil,
        remindAt: PatchField<Date>? = nil,
        remindBefore: PatchField<Int>? = nil,
        minutes: PatchField<Int>? = nil,
        priority: Int32? = nil,
        categoryId: PatchField<String>? = nil,
        projectId: PatchField<String>? = nil,
        tags: [String]? = nil,
        recurrence: PatchField<String>? = nil
    ) {
        self.title = title
        self.notes = notes
        self.dueDate = dueDate
        self.dueTime = dueTime
        self.remindAt = remindAt
        self.remindBefore = remindBefore
        self.minutes = minutes
        self.priority = priority
        self.categoryId = categoryId
        self.projectId = projectId
        self.tags = tags
        self.recurrence = recurrence
    }

    /// True when the patch would change nothing.
    public var isEmpty: Bool { self == TaskPatchBody() }

    enum CodingKeys: String, CodingKey {
        case title, notes, priority, tags, recurrence, minutes
        case dueDate = "due_date"
        case dueTime = "due_time"
        case remindAt = "remind_at"
        case remindBefore = "remind_before"
        case categoryId = "category_id"
        case projectId = "project_id"
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encodeIfPresent(title, forKey: .title)
        try container.encodeIfPresent(notes, forKey: .notes)
        try container.encodeIfPresent(priority, forKey: .priority)
        try container.encodeIfPresent(tags, forKey: .tags)
        try container.encode(dueDate, forKey: .dueDate)
        try container.encode(dueTime, forKey: .dueTime)
        try container.encode(remindAt, forKey: .remindAt)
        try container.encode(remindBefore, forKey: .remindBefore)
        try container.encode(minutes, forKey: .minutes)
        try container.encode(categoryId, forKey: .categoryId)
        try container.encode(projectId, forKey: .projectId)
        try container.encode(recurrence, forKey: .recurrence)
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        title = try container.decodeIfPresent(String.self, forKey: .title)
        notes = try container.decodeIfPresent(String.self, forKey: .notes)
        priority = try container.decodeIfPresent(Int32.self, forKey: .priority)
        tags = try container.decodeIfPresent([String].self, forKey: .tags)
        dueDate = try container.decodePatch(forKey: .dueDate)
        dueTime = try container.decodePatch(forKey: .dueTime)
        remindAt = try container.decodePatch(forKey: .remindAt)
        remindBefore = try container.decodePatch(forKey: .remindBefore)
        minutes = try container.decodePatch(forKey: .minutes)
        categoryId = try container.decodePatch(forKey: .categoryId)
        projectId = try container.decodePatch(forKey: .projectId)
        recurrence = try container.decodePatch(forKey: .recurrence)
    }
}

extension KeyedEncodingContainer {
    mutating func encode<V>(_ field: PatchField<V>?, forKey key: Key) throws {
        switch field {
        case nil: break
        case .clear: try encodeNil(forKey: key)
        case .set(let value): try encode(value, forKey: key)
        }
    }
}

extension KeyedDecodingContainer {
    func decodePatch<V>(forKey key: Key) throws -> PatchField<V>? {
        guard contains(key) else { return nil }
        if try decodeNil(forKey: key) { return .clear }
        return .set(try decode(V.self, forKey: key))
    }
}
