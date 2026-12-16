import Foundation

/// The server, as the store sees it. ``APIRemote`` talks HTTP; tests use a fake.
public protocol TaskdeckRemote: Sendable {
    /// Every row written since `cursor`, deleted rows included.
    func changes(since cursor: Int64) async throws -> ChangeSet
    func createTask(_ draft: TaskDraft) async throws -> TaskItem
    func updateTask(id: String, _ patch: TaskEditPayload) async throws -> TaskItem
    func moveTask(id: String, toList listID: String) async throws -> TaskItem
    /// Completes a task. For a repeating one, `occurrence` is the due date the
    /// client saw, so a repeat of the request can't move it twice.
    func completeTask(id: String, occurrence: DueDate?) async throws -> TaskItem
    /// Moves a repeating task to its next date without completing it.
    func skipTask(id: String, occurrence: DueDate?) async throws -> TaskItem
    func reopenTask(id: String) async throws -> TaskItem
    func deleteTask(id: String) async throws
    func createList(name: String, template: Bool) async throws -> TaskList
    /// Sends what differs between two versions of a list.
    func updateList(id: String, from old: TaskList, to new: TaskList) async throws -> TaskList
    /// Copies a template's open tasks onto `day`, laying out time blocks from
    /// `start` if given. Returns the copies.
    func applyTemplate(id: String, on day: DueDate, at start: DueTime?) async throws -> [TaskItem]
}

/// A partial task update, opaque outside the Kit.
public struct TaskEditPayload: Sendable, Equatable {
    let edit: TaskEdit
}

/// A failed call to the server.
public enum RemoteError: LocalizedError, Equatable {
    /// The server answered with problem details.
    case problem(status: Int, title: String, detail: String?)
    /// The token was missing, wrong or revoked.
    case unauthorized
    /// The server answered with something the client didn't expect.
    case unexpected(status: Int)

    public var errorDescription: String? {
        switch self {
        case .problem(_, let title, let detail): detail ?? title
        case .unauthorized: "The server didn't accept the token. Check it in Settings."
        case .unexpected(let status): "The server answered with an unexpected status (\(status))."
        }
    }
}
