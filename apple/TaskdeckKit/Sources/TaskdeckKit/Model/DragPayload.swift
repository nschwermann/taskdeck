import Foundation

/// What's being dragged between the app's views, carried as plain text so it
/// needs no custom type: a task, or a template to copy.
public enum DragPayload: Hashable, Sendable {
    case task(String)
    case template(String)

    private static let prefix = "taskdeck:"

    public init?(_ text: String) {
        guard text.hasPrefix(Self.prefix) else { return nil }
        let rest = text.dropFirst(Self.prefix.count)
        let parts = rest.split(separator: "/", maxSplits: 1).map(String.init)
        guard parts.count == 2, !parts[1].isEmpty else { return nil }
        switch parts[0] {
        case "task": self = .task(parts[1])
        case "template": self = .template(parts[1])
        default: return nil
        }
    }

    public var text: String {
        switch self {
        case .task(let id): "\(Self.prefix)task/\(id)"
        case .template(let id): "\(Self.prefix)template/\(id)"
        }
    }
}
