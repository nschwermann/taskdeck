import SwiftUI
import TaskdeckKit

/// A task in a list: its row, selectable, with a context menu and (on iPhone) swipes.
struct TaskListRow: View {
    @Environment(TaskdeckStore.self) private var store
    @Environment(AgendaStore.self) private var agenda
    let task: TaskItem
    let showList: Bool

    var body: some View {
        TaskRow(task: task, showList: showList)
            .tag(task.id)
            .contextMenu { menu }
            #if os(iOS)
            .swipeActions(edge: .leading) {
                Button { toggle() } label: {
                    Label(task.isDone ? "Reopen" : "Done", systemImage: task.isDone ? "arrow.uturn.backward" : "checkmark")
                }
                .tint(.green)
            }
            .swipeActions(edge: .trailing) {
                Button(role: .destructive) { Task { await store.delete(task.id) } } label: {
                    Label("Delete", systemImage: "trash")
                }
            }
            #endif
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
