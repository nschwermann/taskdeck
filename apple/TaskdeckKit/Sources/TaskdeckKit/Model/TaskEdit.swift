import Foundation
import TaskdeckAPI

/// The changes between two versions of a task, as the server's partial update.
///
/// Editors work on a copy of a ``TaskItem``; the store diffs the copy against
/// the original and sends only what changed. Clearing an optional field sends
/// an explicit `null`.
struct TaskEdit: Equatable {
    var patch: TaskPatchBody
    /// Set when the task moves to another list, which has its own endpoint.
    var listID: String?
    /// Set when the task's done state flips, which has its own endpoints.
    var isDone: Bool?

    init(from old: TaskItem, to new: TaskItem) {
        var patch = TaskPatchBody()
        if new.title != old.title { patch.title = new.title }
        if new.notes != old.notes { patch.notes = new.notes }
        if new.dueDate != old.dueDate { patch.dueDate = Self.field(new.dueDate?.description) }
        // The server clears the time along with the date.
        if new.dueTime != old.dueTime, new.dueDate != nil { patch.dueTime = Self.field(new.dueTime?.description) }
        // A relative reminder is sent as minutes and the server works out the
        // instant; a fixed one (or none) as the instant.
        if let minutes = new.remindBefore {
            if minutes != old.remindBefore { patch.remindBefore = .set(minutes) }
        } else if new.remindAt != old.remindAt || old.remindBefore != nil {
            patch.remindAt = Self.field(new.remindAt)
        }
        if new.priority != old.priority { patch.priority = Int32(new.priority) }
        if new.categoryID != old.categoryID { patch.categoryId = Self.field(new.categoryID) }
        if new.projectID != old.projectID { patch.projectId = Self.field(new.projectID) }
        if new.tags != old.tags { patch.tags = new.tags }
        if new.recurrence != old.recurrence { patch.recurrence = Self.field(new.recurrence) }
        if new.minutes != old.minutes { patch.minutes = Self.field(new.minutes) }
        self.patch = patch
        self.listID = new.listID != old.listID ? new.listID : nil
        self.isDone = new.isDone != old.isDone ? new.isDone : nil
    }

    var isEmpty: Bool { patch.isEmpty && listID == nil && isDone == nil }

    private static func field<V>(_ value: V?) -> PatchField<V>? {
        value.map(PatchField.set) ?? .clear
    }
}
