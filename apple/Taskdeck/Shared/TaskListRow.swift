import SwiftUI
import TaskdeckKit

/// A task in a list: its row, selectable and draggable, with a context menu
/// and swipes (two fingers on a Mac's trackpad).
struct TaskListRow: View {
    @Environment(TaskdeckStore.self) private var store
    @Environment(AgendaStore.self) private var agenda
    let task: TaskItem
    let showList: Bool
    @State private var rescheduling = false

    var body: some View {
        TaskRow(task: task, showList: showList)
            .tag(task.id)
            .draggable(DragPayload.task(task.id).text) { DragPreview(title: task.title) }
            .contextMenu { menu }
            .swipeActions(edge: .leading) {
                Button { toggle() } label: {
                    Label(task.isDone ? "Reopen" : "Done", systemImage: task.isDone ? "arrow.uturn.backward" : "checkmark")
                }
                .tint(.green)
                if !task.isDone {
                    Button { snooze(days: 1) } label: { Label("Tomorrow", systemImage: "sunrise") }
                        .tint(.orange)
                }
            }
            .swipeActions(edge: .trailing) {
                Button(role: .destructive) { Task { await store.delete(task.id) } } label: {
                    Label("Delete", systemImage: "trash")
                }
                if !task.isDone {
                    Button { rescheduling = true } label: { Label("Reschedule", systemImage: "calendar") }
                        .tint(.purple)
                    Button { agenda.newBlock(on: task.dueDate, for: task) } label: { Label("Time", systemImage: "calendar.badge.plus") }
                        .tint(.blue)
                }
            }
            .sheet(isPresented: $rescheduling) { RescheduleSheet(task: task) }
    }

    /// Pushes the task back by days from its due date (or today, if it's
    /// overdue or has none), keeping its time.
    private func snooze(days: Int) {
        let today = DueDate(.now)
        let from = max(task.dueDate ?? today, today)
        setDue(from.adding(days: days))
    }

    @ViewBuilder
    private var menu: some View {
        Button(task.isDone ? "Mark as Open" : "Mark as Done") { toggle() }
        if task.recurrence != nil && !task.isDone {
            Button("Skip This One") { Task { await store.skip(task.id) } }
        }
        if !task.isDone {
            Button("Set Time Aside…") { agenda.newBlock(on: task.dueDate, for: task) }
        }
        Menu("Priority") {
            ForEach(0..<4) { level in
                Button(Priority.names[level]) {
                    var edited = task
                    edited.priority = level
                    Task { await store.save(edited) }
                }
            }
        }
        if !task.isDone {
            Button("Reschedule…") { rescheduling = true }
        }
        Menu("Due") {
            Button("Today") { setDue(DueDate(.now)) }
            Button("Tomorrow") { setDue(DueDate(.now).adding(days: 1)) }
            Button("Next Week") { setDue(DueDate(.now).adding(days: 7)) }
            Button("No Date") { setDue(nil) }
        }
        Divider()
        Button("Delete", role: .destructive) { Task { await store.delete(task.id) } }
    }

    private func toggle() {
        Task { await store.setDone(task.id, !task.isDone) }
    }

    /// A new due date; the time stays, unless the date goes.
    private func setDue(_ date: DueDate?) {
        var edited = task
        edited.dueDate = date
        if date == nil { edited.dueTime = nil }
        Task { await store.save(edited) }
    }
}

#if os(macOS)
extension View {
    /// Space completes the selected task, and Delete deletes it.
    func taskKeys(selection: String?) -> some View { modifier(TaskKeys(selection: selection)) }
}

private struct TaskKeys: ViewModifier {
    @Environment(TaskdeckStore.self) private var store
    let selection: String?

    func body(content: Content) -> some View {
        content
            .onKeyPress(.space) {
                guard let id = selection, let task = store.task(id) else { return .ignored }
                Task { await store.setDone(id, !task.isDone) }
                return .handled
            }
            .onDeleteCommand {
                if let id = selection { Task { await store.delete(id) } }
            }
    }
}
#endif
