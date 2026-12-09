import Foundation

/// The `taskdeck://` links the widgets, controls and shortcuts open the app with.
public enum AppLink: Equatable, Sendable {
    /// Start dictating a new task.
    case dictate

    public static let scheme = "taskdeck"

    public init?(_ url: URL) {
        guard url.scheme?.lowercased() == Self.scheme else { return nil }
        switch url.host()?.lowercased() {
        case "dictate": self = .dictate
        default: return nil
        }
    }

    public var url: URL {
        switch self {
        case .dictate: URL(string: "\(Self.scheme)://dictate")!
        }
    }
}
