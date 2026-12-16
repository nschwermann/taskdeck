import Foundation
@testable import TaskdeckKit

/// A fixed calendar so date tests don't depend on the machine's time zone.
let utc: Calendar = {
    var calendar = Calendar(identifier: .gregorian)
    calendar.timeZone = TimeZone(identifier: "UTC")!
    return calendar
}()

func day(_ text: String) -> DueDate { DueDate(text)! }

func task(
    _ id: String, list: String = "inbox", parent: String? = nil, due: String? = nil, time: String? = nil,
    priority: Int = 0, position: Int64 = 0, done: Bool = false, project: String? = nil
) -> TaskItem {
    TaskItem(
        id: id, listID: list, parentID: parent, title: id, isDone: done,
        dueDate: due.map(day), dueTime: time.flatMap(DueTime.init), priority: priority,
        projectID: project, position: position
    )
}

func snapshot(_ tasks: [TaskItem], lists: [TaskList] = [TaskList(id: "inbox", name: "Inbox", position: 0)]) -> Snapshot {
    var snapshot = Snapshot()
    var changes = ChangeSet(cursor: 1)
    changes.tasks = tasks
    changes.lists = lists
    snapshot.apply(changes)
    return snapshot
}

/// A server that records calls and answers from a script.
actor FakeRemote: TaskdeckRemote {
    var changeSets: [ChangeSet] = []
    var failNextWrite: (any Error)?
    var failNextPull: (any Error)?
    private(set) var calls: [String] = []
    private var tasks: [String: TaskItem] = [:]

    init(tasks: [TaskItem] = []) {
        for task in tasks { self.tasks[task.id] = task }
    }

    func failNext(with error: any Error) { failNextWrite = error }
    func failNextPull(with error: any Error) { failNextPull = error }
    func queue(_ changes: ChangeSet) { changeSets.append(changes) }

    func changes(since cursor: Int64) async throws -> ChangeSet {
        calls.append("changes \(cursor)")
        if let error = failNextPull {
            failNextPull = nil
            throw error
        }
        return changeSets.isEmpty ? ChangeSet(cursor: cursor) : changeSets.removeFirst()
    }

    func createTask(_ draft: TaskDraft) async throws -> TaskItem {
        try checkFailure()
        calls.append("create \(draft.title)")
        let task = TaskItem(id: "new-\(tasks.count)", listID: draft.listID ?? "inbox", title: draft.title,
                            dueDate: draft.dueDate, dueTime: draft.dueTime, priority: draft.priority, projectID: draft.projectID,
                            tags: draft.tags, recurrence: draft.recurrence)
        tasks[task.id] = task
        return task
    }

    func updateTask(id: String, _ payload: TaskEditPayload) async throws -> TaskItem {
        try checkFailure()
        calls.append("update \(id)")
        var task = tasks[id]!
        if let title = payload.edit.patch.title { task.title = title }
        task.rev += 1
        tasks[id] = task
        return task
    }

    func moveTask(id: String, toList listID: String) async throws -> TaskItem {
        try checkFailure()
        calls.append("move \(id) \(listID)")
        tasks[id]!.listID = listID
        return tasks[id]!
    }

    func completeTask(id: String, occurrence: DueDate?) async throws -> TaskItem {
        try checkFailure()
        calls.append("complete \(id)" + (occurrence.map { " \($0)" } ?? ""))
        advanceOrClose(id)
        return tasks[id]!
    }

    func skipTask(id: String, occurrence: DueDate?) async throws -> TaskItem {
        try checkFailure()
        calls.append("skip \(id)" + (occurrence.map { " \($0)" } ?? ""))
        advanceOrClose(id)
        return tasks[id]!
    }

    /// A repeating task moves to its next date; any other task closes.
    private func advanceOrClose(_ id: String) {
        if tasks[id]!.recurrence != nil, let next = tasks[id]!.nextDueDate {
            tasks[id]!.dueDate = next
            tasks[id]!.nextDueDate = next.adding(days: 7)
        } else {
            tasks[id]!.isDone = true
        }
    }

    func reopenTask(id: String) async throws -> TaskItem {
        try checkFailure()
        calls.append("reopen \(id)")
        tasks[id]!.isDone = false
        return tasks[id]!
    }

    func deleteTask(id: String) async throws {
        try checkFailure()
        calls.append("delete \(id)")
        tasks[id] = nil
    }

    func createList(name: String, template: Bool) async throws -> TaskList {
        try checkFailure()
        calls.append(template ? "template \(name)" : "list \(name)")
        return TaskList(id: "list-\(name)", name: name, position: 1, isTemplate: template)
    }

    func updateList(id: String, from old: TaskList, to new: TaskList) async throws -> TaskList {
        try checkFailure()
        calls.append("update list \(id)")
        return new
    }

    func applyTemplate(id: String, on day: DueDate, at start: DueTime?) async throws -> [TaskItem] {
        try checkFailure()
        calls.append("apply \(id) \(day)\(start.map { " \($0)" } ?? "")")
        return [TaskItem(id: "copy-\(id)", listID: "inbox", title: "copy", dueDate: day)]
    }

    private func checkFailure() throws {
        if let error = failNextWrite {
            failNextWrite = nil
            throw error
        }
    }
}
