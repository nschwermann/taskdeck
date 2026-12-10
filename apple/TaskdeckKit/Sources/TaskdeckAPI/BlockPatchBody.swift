import Foundation

/// The body of `PATCH /v1/blocks/{id}`, used in place of the generated
/// `Components.Schemas.BlockPatch` so it can send `null` (see ``TaskPatchBody``).
public struct BlockPatchBody: Codable, Hashable, Sendable {
    /// A new title; empty clears it.
    public var title: String?
    public var date: String?
    public var start: String?
    public var minutes: Int32?
    public var taskId: PatchField<String>?
    public var protected: PatchField<Bool>?
    public var recurrence: PatchField<String>?

    public init(
        title: String? = nil,
        date: String? = nil,
        start: String? = nil,
        minutes: Int32? = nil,
        taskId: PatchField<String>? = nil,
        protected: PatchField<Bool>? = nil,
        recurrence: PatchField<String>? = nil
    ) {
        self.title = title
        self.date = date
        self.start = start
        self.minutes = minutes
        self.taskId = taskId
        self.protected = protected
        self.recurrence = recurrence
    }

    /// True when the patch would change nothing.
    public var isEmpty: Bool { self == BlockPatchBody() }

    enum CodingKeys: String, CodingKey {
        case title, date, start, minutes, protected, recurrence
        case taskId = "task_id"
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encodeIfPresent(title, forKey: .title)
        try container.encodeIfPresent(date, forKey: .date)
        try container.encodeIfPresent(start, forKey: .start)
        try container.encodeIfPresent(minutes, forKey: .minutes)
        try container.encode(taskId, forKey: .taskId)
        try container.encode(protected, forKey: .protected)
        try container.encode(recurrence, forKey: .recurrence)
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        title = try container.decodeIfPresent(String.self, forKey: .title)
        date = try container.decodeIfPresent(String.self, forKey: .date)
        start = try container.decodeIfPresent(String.self, forKey: .start)
        minutes = try container.decodeIfPresent(Int32.self, forKey: .minutes)
        taskId = try container.decodePatch(forKey: .taskId)
        protected = try container.decodePatch(forKey: .protected)
        recurrence = try container.decodePatch(forKey: .recurrence)
    }
}
