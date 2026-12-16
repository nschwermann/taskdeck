import Foundation

/// The body of `PATCH /v1/lists/{id}`, used in place of the generated
/// `Components.Schemas.ListPatch` so it can send `null` (see ``TaskPatchBody``).
public struct ListPatchBody: Codable, Hashable, Sendable {
    public var name: String?
    public var template: Bool?
    /// A routine's repeat rule; only a template can have one.
    public var recurrence: PatchField<String>?
    /// When a routine's run lays out its blocks, as `HH:MM`.
    public var startTime: PatchField<String>?

    public init(name: String? = nil, template: Bool? = nil, recurrence: PatchField<String>? = nil, startTime: PatchField<String>? = nil) {
        self.name = name
        self.template = template
        self.recurrence = recurrence
        self.startTime = startTime
    }

    /// True when the patch would change nothing.
    public var isEmpty: Bool { self == ListPatchBody() }

    enum CodingKeys: String, CodingKey {
        case name, template, recurrence
        case startTime = "start_time"
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encodeIfPresent(name, forKey: .name)
        try container.encodeIfPresent(template, forKey: .template)
        try container.encode(recurrence, forKey: .recurrence)
        try container.encode(startTime, forKey: .startTime)
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        name = try container.decodeIfPresent(String.self, forKey: .name)
        template = try container.decodeIfPresent(Bool.self, forKey: .template)
        recurrence = try container.decodePatch(forKey: .recurrence)
        startTime = try container.decodePatch(forKey: .startTime)
    }
}
