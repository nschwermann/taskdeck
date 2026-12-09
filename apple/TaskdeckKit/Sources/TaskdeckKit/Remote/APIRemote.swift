import Foundation
import OpenAPIRuntime
import TaskdeckAPI

/// ``TaskdeckRemote`` over HTTP, through the client generated from the OpenAPI spec.
public struct APIRemote: TaskdeckRemote {
    private let client: Client

    public init(serverURL: URL, token: String, session: URLSession = .shared) {
        client = .taskdeck(serverURL: serverURL, token: token, session: session)
    }

    /// Checks that the server answers and accepts the token.
    public func verify() async throws {
        _ = try await changes(since: Int64.max - 1)
    }

    public func changes(since cursor: Int64) async throws -> ChangeSet {
        switch try await client.getChanges(query: .init(since: cursor)) {
        case .ok(let response):
            let body = try response.body.json
            var changes = ChangeSet(cursor: body.cursor)
            for list in body.lists {
                if list.deletedAt != nil { changes.deleted.insert(list.id) } else { changes.lists.append(TaskList(list)) }
            }
            for task in body.tasks {
                if task.deletedAt != nil { changes.deleted.insert(task.id) } else { changes.tasks.append(try TaskItem(task)) }
            }
            for project in body.projects {
                if project.deletedAt != nil { changes.deleted.insert(project.id) } else { changes.projects.append(Project(project)) }
            }
            for category in body.categories {
                if category.deletedAt != nil { changes.deleted.insert(category.id) } else { changes.categories.append(Category(category)) }
            }
            return changes
        case .unauthorized: throw RemoteError.unauthorized
        case .badRequest(let response): throw try Self.problem(response.body.applicationProblemJson)
        case .undocumented(let status, _): throw RemoteError.unexpected(status: status)
        }
    }

    public func createTask(_ draft: TaskDraft) async throws -> TaskItem {
        let body = Components.Schemas.NewTask(
            categoryId: draft.categoryID,
            dueDate: draft.dueDate?.description,
            dueTime: draft.dueDate == nil ? nil : draft.dueTime?.description,
            listId: draft.listID,
            notes: draft.notes.isEmpty ? nil : draft.notes,
            parentId: draft.parentID,
            priority: draft.priority == 0 ? nil : Int32(draft.priority),
            projectId: draft.projectID,
            recurrence: draft.recurrence,
            remindAt: draft.remindAt,
            tags: draft.tags.isEmpty ? nil : draft.tags,
            title: draft.title
        )
        switch try await client.createTask(body: .json(body)) {
        case .created(let response): return try TaskItem(response.body.json)
        case .unauthorized: throw RemoteError.unauthorized
        case .badRequest(let r): throw try Self.problem(r.body.applicationProblemJson)
        case .notFound(let r): throw try Self.problem(r.body.applicationProblemJson)
        case .unprocessableContent(let r): throw try Self.problem(r.body.applicationProblemJson)
        case .conflict(let r): throw try Self.problem(r.body.applicationProblemJson)
        case .undocumented(let status, _): throw RemoteError.unexpected(status: status)
        }
    }

    public func updateTask(id: String, _ payload: TaskEditPayload) async throws -> TaskItem {
        switch try await client.updateTask(path: .init(id: id), body: .json(payload.edit.patch)) {
        case .ok(let response): return try TaskItem(response.body.json)
        case .unauthorized: throw RemoteError.unauthorized
        case .badRequest(let r): throw try Self.problem(r.body.applicationProblemJson)
        case .notFound(let r): throw try Self.problem(r.body.applicationProblemJson)
        case .unprocessableContent(let r): throw try Self.problem(r.body.applicationProblemJson)
        case .undocumented(let status, _): throw RemoteError.unexpected(status: status)
        }
    }

    public func moveTask(id: String, toList listID: String) async throws -> TaskItem {
        switch try await client.moveTask(path: .init(id: id), body: .json(.init(listId: listID))) {
        case .ok(let response): return try TaskItem(response.body.json)
        case .unauthorized: throw RemoteError.unauthorized
        case .badRequest(let r): throw try Self.problem(r.body.applicationProblemJson)
        case .notFound(let r): throw try Self.problem(r.body.applicationProblemJson)
        case .unprocessableContent(let r): throw try Self.problem(r.body.applicationProblemJson)
        case .undocumented(let status, _): throw RemoteError.unexpected(status: status)
        }
    }

    public func completeTask(id: String, occurrence: DueDate?) async throws -> TaskItem {
        switch try await client.completeTask(path: .init(id: id), body: occurrence.map { .json(.init(occurrence: $0.description)) }) {
        case .ok(let response): return try TaskItem(response.body.json)
        case .unauthorized: throw RemoteError.unauthorized
        case .badRequest(let r): throw try Self.problem(r.body.applicationProblemJson)
        case .notFound(let r): throw try Self.problem(r.body.applicationProblemJson)
        case .undocumented(let status, _): throw RemoteError.unexpected(status: status)
        }
    }

    public func skipTask(id: String, occurrence: DueDate?) async throws -> TaskItem {
        switch try await client.skipTask(path: .init(id: id), body: occurrence.map { .json(.init(occurrence: $0.description)) }) {
        case .ok(let response): return try TaskItem(response.body.json)
        case .unauthorized: throw RemoteError.unauthorized
        case .badRequest(let r): throw try Self.problem(r.body.applicationProblemJson)
        case .notFound(let r): throw try Self.problem(r.body.applicationProblemJson)
        case .unprocessableContent(let r): throw try Self.problem(r.body.applicationProblemJson)
        case .undocumented(let status, _): throw RemoteError.unexpected(status: status)
        }
    }

    public func reopenTask(id: String) async throws -> TaskItem {
        switch try await client.reopenTask(path: .init(id: id)) {
        case .ok(let response): return try TaskItem(response.body.json)
        case .unauthorized: throw RemoteError.unauthorized
        case .badRequest(let r): throw try Self.problem(r.body.applicationProblemJson)
        case .notFound(let r): throw try Self.problem(r.body.applicationProblemJson)
        case .undocumented(let status, _): throw RemoteError.unexpected(status: status)
        }
    }

    public func deleteTask(id: String) async throws {
        switch try await client.deleteTask(path: .init(id: id)) {
        case .noContent: return
        case .unauthorized: throw RemoteError.unauthorized
        case .notFound(let r): throw try Self.problem(r.body.applicationProblemJson)
        case .undocumented(let status, _): throw RemoteError.unexpected(status: status)
        }
    }

    public func createList(name: String) async throws -> TaskList {
        switch try await client.createList(body: .json(.init(name: name))) {
        case .created(let response): return TaskList(try response.body.json)
        case .unauthorized: throw RemoteError.unauthorized
        case .badRequest(let r): throw try Self.problem(r.body.applicationProblemJson)
        case .unprocessableContent(let r): throw try Self.problem(r.body.applicationProblemJson)
        case .undocumented(let status, _): throw RemoteError.unexpected(status: status)
        }
    }

    private static func problem(_ problem: Components.Schemas.Problem) -> RemoteError {
        .problem(status: Int(problem.status), title: problem.title, detail: problem.detail)
    }
}

// MARK: - Mapping from the generated types

extension TaskList {
    init(_ list: Components.Schemas.List) {
        self.init(id: list.id, name: list.name, position: list.position)
    }
}

extension Project {
    init(_ project: Components.Schemas.Project) {
        self.init(
            id: project.id, slug: project.slug, name: project.name,
            color: LabelColor(rawValue: project.color.rawValue) ?? .gray, archived: project.archived
        )
    }
}

extension Category {
    init(_ category: Components.Schemas.Category) {
        self.init(id: category.id, slug: category.slug, name: category.name, color: LabelColor(rawValue: category.color.rawValue) ?? .gray)
    }
}

extension TaskItem {
    init(_ task: Components.Schemas.Task) throws {
        self.init(
            id: task.id,
            listID: task.listId,
            parentID: task.parentId,
            title: task.title,
            notes: task.notes,
            isDone: task.status == .done,
            dueDate: try task.dueDate.map(Self.parse(DueDate.init)),
            dueTime: try task.dueTime.map(Self.parse(DueTime.init)),
            remindAt: task.remindAt,
            remindBefore: task.remindBefore.map(Int.init),
            priority: Int(task.priority),
            categoryID: task.categoryId,
            projectID: task.projectId,
            tags: task.tags,
            recurrence: task.recurrence,
            nextDueDate: try task.nextDueDate.map(Self.parse(DueDate.init)),
            position: task.position,
            completedAt: task.completedAt,
            createdBy: task.createdBy,
            createdAt: task.createdAt,
            updatedAt: task.updatedAt,
            rev: task.rev
        )
    }

    private static func parse<T>(_ make: @escaping (String) -> T?) -> (String) throws -> T {
        { text in
            guard let value = make(text) else { throw RemoteError.problem(status: 0, title: "Bad date from server", detail: text) }
            return value
        }
    }
}
