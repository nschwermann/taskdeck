import Foundation
import Observation

/// The app's state: the local copy of the data, and every change to it.
///
/// Writes show at once and roll back, with ``banner`` set, if the server
/// rejects them. ``sync()`` pulls everything changed since the last pull.
@MainActor
@Observable
public final class TaskdeckStore {
    /// The local copy of the server's data.
    public private(set) var snapshot: Snapshot
    /// True while a pull is running.
    public private(set) var isSyncing = false
    /// When the last pull finished.
    public private(set) var lastSynced: Date?
    /// Writes sent to the server and not yet answered.
    public private(set) var savesInFlight = 0
    /// When the server last confirmed a write.
    public private(set) var lastSaved: Date?
    /// True when the last call couldn't reach the server at all.
    public private(set) var isOffline = false
    /// An error for the person to see, cleared by the UI once shown.
    public var banner: String?
    /// True once the server has rejected the token; the UI should ask for a new one.
    public private(set) var needsSignIn = false

    private let remote: any TaskdeckRemote
    private let persistence: any SnapshotPersistence
    private let reminders: (any ReminderScheduling)?
    /// Tasks with a write in flight; pulls leave them alone.
    private var pending: Set<String> = []
    /// The pauses between the extra pulls after an add.
    private let followUpSyncs: [Duration]

    /// - Parameter followUpSyncs: After adding a task, pull again after each of
    ///   these pauses in turn. A server with a curator tidies new tasks a few
    ///   seconds after they arrive, and this brings the tidied version back
    ///   without waiting for the next regular sync.
    public init(
        remote: any TaskdeckRemote,
        persistence: any SnapshotPersistence,
        reminders: (any ReminderScheduling)? = nil,
        followUpSyncs: [Duration] = [.seconds(4), .seconds(8)]
    ) {
        self.remote = remote
        self.persistence = persistence
        self.reminders = reminders
        self.followUpSyncs = followUpSyncs
        self.snapshot = persistence.load() ?? Snapshot()
    }

    // MARK: Reading

    /// The sections `view` shows today.
    public func sections(for view: SmartView, showCompleted: Bool = false, now: Date = .now) -> [TaskSection] {
        snapshot.sections(for: view, today: DueDate(now), showCompleted: showCompleted)
    }

    public func task(_ id: String) -> TaskItem? { snapshot.tasks[id] }
    public func list(_ id: String) -> TaskList? { snapshot.lists[id] }
    public func project(_ id: String?) -> Project? { id.flatMap { snapshot.projects[$0] } }
    public func category(_ id: String?) -> Category? { id.flatMap { snapshot.categories[$0] } }

    /// The list new tasks go to when none is chosen: the first one.
    public var defaultList: TaskList? { snapshot.sortedLists.first }

    /// What the app is doing with the server, for a status line.
    public var syncStatus: SyncStatus {
        if savesInFlight > 0 { return .saving }
        if isOffline { return .offline }
        if isSyncing { return .syncing }
        let last = [lastSynced, lastSaved].compactMap(\.self).max()
        return last.map(SyncStatus.upToDate) ?? .notYet
    }

    // MARK: Syncing

    /// Pulls every change since the last pull and saves the result.
    public func sync() async {
        guard !isSyncing else { return }
        isSyncing = true
        defer { isSyncing = false }
        do {
            let changes = try await remote.changes(since: snapshot.cursor)
            snapshot.apply(changes, keeping: pending)
            lastSynced = .now
            isOffline = false
            needsSignIn = false
            persist()
        } catch {
            report(error, quietly: true)
        }
    }

    // MARK: Writing

    /// Adds a task. Returns it once the server has it, or `nil` on failure.
    @discardableResult
    public func add(_ draft: TaskDraft) async -> TaskItem? {
        var draft = draft
        draft.title = draft.title.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !draft.title.isEmpty else { return nil }
        if draft.listID == nil && draft.parentID == nil { draft.listID = defaultList?.id }
        do {
            let task = try await saving { try await remote.createTask(draft) }
            snapshot.tasks[task.id] = task
            persist()
            pullSoon()
            return task
        } catch {
            report(error)
            return nil
        }
    }

    /// Pulls again after each of ``followUpSyncs``, to pick up the server's
    /// tidy-up of a task just added.
    private func pullSoon() {
        guard !followUpSyncs.isEmpty else { return }
        let pauses = followUpSyncs
        Task { [weak self] in
            for pause in pauses {
                try? await Task.sleep(for: pause)
                guard let self else { return }
                await self.sync()
            }
        }
    }

    /// Adds a task from a quick-add line (see ``QuickAdd``), resolving `#proj/`
    /// and `#cat/` slugs. Unknown slugs become free tags so nothing typed is
    /// lost. A line that names no date or repeat gets `defaultDue`.
    @discardableResult
    public func quickAdd(_ text: String, listID: String?, defaultDue: DueDate? = nil, now: Date = .now) async -> TaskItem? {
        let parsed = QuickAdd(text, today: DueDate(now))
        var draft = TaskDraft(title: parsed.title, listID: listID)
        draft.dueDate = parsed.dueDate ?? defaultDue
        draft.dueTime = parsed.dueTime
        draft.recurrence = parsed.recurrence
        draft.priority = parsed.priority ?? 0
        draft.tags = parsed.tags
        if let slug = parsed.projectSlug {
            if let project = snapshot.projects.values.first(where: { $0.slug == slug }) { draft.projectID = project.id }
            else { draft.tags.append(slug) }
        }
        if let slug = parsed.categorySlug {
            if let category = snapshot.categories.values.first(where: { $0.slug == slug }) { draft.categoryID = category.id }
            else { draft.tags.append(slug) }
        }
        return await add(draft)
    }

    /// Marks a task done or open. Completing a repeating task moves it to its
    /// next date instead; it stays open.
    public func setDone(_ id: String, _ done: Bool) async {
        guard var edited = snapshot.tasks[id], edited.isDone != done else { return }
        if done, edited.recurrence != nil {
            await advance(edited, skipping: false)
            return
        }
        edited.isDone = done
        edited.completedAt = done ? .now : nil
        await save(edited)
    }

    /// Saves an edited copy of a task, sending only what changed.
    public func save(_ edited: TaskItem) async {
        guard let original = snapshot.tasks[edited.id] else { return }
        var edited = edited
        edited.followDueTime()
        let edit = TaskEdit(from: original, to: edited)
        guard !edit.isEmpty else { return }
        snapshot.tasks[edited.id] = edited
        pending.insert(edited.id)
        defer { pending.remove(edited.id) }
        do {
            let latest = try await saving { [remote] in
                var latest = original
                if let listID = edit.listID { latest = try await remote.moveTask(id: edited.id, toList: listID) }
                if !edit.patch.isEmpty { latest = try await remote.updateTask(id: edited.id, TaskEditPayload(edit: edit)) }
                if let done = edit.isDone {
                    latest = try await done
                        ? remote.completeTask(id: edited.id, occurrence: original.dueDate)
                        : remote.reopenTask(id: edited.id)
                }
                return latest
            }
            snapshot.tasks[edited.id] = latest
            persist()
        } catch {
            // Roll back to what the server last confirmed, then pull in case it
            // took part of the change.
            snapshot.tasks[edited.id] = original
            report(error)
            pending.remove(edited.id)
            await sync()
        }
    }

    /// Moves a repeating task to its next date without completing it.
    public func skip(_ id: String) async {
        guard let task = snapshot.tasks[id], task.recurrence != nil, !task.isDone else { return }
        await advance(task, skipping: true)
    }

    /// Completes or skips the current occurrence of a repeating task. The
    /// task moves to its next date at once when that's known; the server's
    /// answer, which also reopens its subtasks, replaces it either way.
    private func advance(_ task: TaskItem, skipping: Bool) async {
        var moved = task
        if let next = task.nextDueDate, next > DueDate(.now) { moved.dueDate = next }
        moved.followDueTime()
        snapshot.tasks[task.id] = moved
        pending.insert(task.id)
        defer { pending.remove(task.id) }
        do {
            let latest = try await saving { [remote] in
                try await skipping
                    ? remote.skipTask(id: task.id, occurrence: task.dueDate)
                    : remote.completeTask(id: task.id, occurrence: task.dueDate)
            }
            snapshot.tasks[task.id] = latest
            persist()
        } catch {
            snapshot.tasks[task.id] = task
            report(error)
            pending.remove(task.id)
            await sync()
            return
        }
        // Pick up the subtasks the server reopened.
        await sync()
    }

    /// Deletes a task (and, on the server, its subtasks).
    public func delete(_ id: String) async {
        guard let original = snapshot.tasks[id] else { return }
        let children = snapshot.tasks.values.filter { $0.parentID == id }
        snapshot.tasks[id] = nil
        for child in children { snapshot.tasks[child.id] = nil }
        do {
            try await saving { try await remote.deleteTask(id: id) }
            persist()
        } catch {
            snapshot.tasks[id] = original
            for child in children { snapshot.tasks[child.id] = child }
            report(error)
        }
    }

    /// Creates a list, or a template, at the end.
    @discardableResult
    public func addList(named name: String, template: Bool = false) async -> TaskList? {
        let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty else { return nil }
        do {
            let list = try await saving { try await remote.createList(name: name, template: template) }
            snapshot.lists[list.id] = list
            persist()
            return list
        } catch {
            report(error)
            return nil
        }
    }

    /// Saves an edited copy of a list: its name, whether it's a template, and
    /// a routine's rule and start time. Shows at once; rolls back if refused.
    public func save(_ edited: TaskList) async {
        guard let original = snapshot.lists[edited.id], original != edited else { return }
        snapshot.lists[edited.id] = edited
        do {
            let latest = try await saving { try await remote.updateList(id: edited.id, from: original, to: edited) }
            snapshot.lists[edited.id] = latest
            persist()
        } catch {
            snapshot.lists[edited.id] = original
            report(error)
        }
    }

    /// Copies a template's open tasks onto `day`, with time blocks laid out
    /// from `start` if given. Returns the copies, or `nil` on failure.
    @discardableResult
    public func apply(template id: String, on day: DueDate, at start: DueTime? = nil) async -> [TaskItem]? {
        do {
            let copies = try await saving { try await remote.applyTemplate(id: id, on: day, at: start) }
            for task in copies { snapshot.tasks[task.id] = task }
            persist()
            return copies
        } catch {
            report(error)
            return nil
        }
    }

    /// Forgets the local copy, as on signing out.
    public func eraseLocalCopy() {
        snapshot = Snapshot()
        try? persistence.erase()
        Task { await reminders?.reschedule([]) }
    }

    // MARK: Helpers

    /// Runs one write, counting it in ``savesInFlight`` for the status line.
    private func saving<T: Sendable>(_ write: () async throws -> T) async throws -> T {
        savesInFlight += 1
        defer { savesInFlight -= 1 }
        let result = try await write()
        lastSaved = .now
        isOffline = false
        return result
    }

    private func persist() {
        try? persistence.save(snapshot)
        // Templates are outlines: their tasks never remind.
        let tasks = snapshot.scheduledTasks
        if let reminders { Task { await reminders.reschedule(tasks) } }
    }

    private func report(_ error: any Error, quietly: Bool = false) {
        if case RemoteError.unauthorized = error { needsSignIn = true }
        let unreachable = (error as? URLError) != nil
        if unreachable { isOffline = true }
        // A failed background pull while offline shows in the status line, not a banner.
        if quietly, unreachable { return }
        banner = error.localizedDescription
    }
}
