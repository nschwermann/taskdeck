import SwiftUI
import TaskdeckKit

/// A task in a list: its row with a hairline under it. Clicking opens it;
/// it drags onto days, lists and the calendar, and swipes (two fingers on a
/// Mac's trackpad) to finish, snooze, reschedule or delete it.
struct TaskListRow: View {
    @Environment(TaskdeckStore.self) private var store
    @Environment(AgendaStore.self) private var agenda
    @Environment(Inspector.self) private var inspector
    let task: TaskItem
    let showList: Bool
    @State private var rescheduling = false

    var body: some View {
        SwipeRow(leading: leading, trailing: trailing) {
            TaskRow(task: task, showList: showList)
                .padding(.horizontal, 4)
                .hoverHighlight(inset: -4)
                .overlay(alignment: .bottom) { Rectangle().fill(Theme.hairline).frame(height: 1) }
        }
        .onTapGesture { inspector.show(task: task.id) }
        .draggable(DragPayload.task(task.id).text) { DragPreview(title: task.title) }
        .contextMenu { menu }
        .sheet(isPresented: $rescheduling) { RescheduleSheet(task: task) }
        .accessibilityAction(named: "Open") { inspector.show(task: task.id) }
    }

    private var leading: [SwipeAction] {
        var actions = [SwipeAction(title: task.isDone ? "Reopen" : "Done", symbol: task.isDone ? "arrow.uturn.backward" : "checkmark", tint: .green) { toggle() }]
        if !task.isDone {
            actions.append(SwipeAction(title: "Tomorrow", symbol: "sunrise", tint: .orange) { snooze(days: 1) })
            if task.dueDate != nil && task.recurrence == nil {
                actions.append(SwipeAction(title: "Backlog", symbol: "tray.and.arrow.down", tint: .gray) { setDue(nil) })
            }
        }
        return actions
    }

    private var trailing: [SwipeAction] {
        var actions: [SwipeAction] = []
        if !task.isDone {
            actions.append(SwipeAction(title: "Reschedule", symbol: "calendar", tint: .purple) { rescheduling = true })
            actions.append(SwipeAction(title: "Time", symbol: "calendar.badge.plus", tint: .blue) { agenda.newBlock(on: task.dueDate, for: task) })
        }
        actions.append(SwipeAction(title: "Delete", symbol: "trash", tint: Theme.alert) { Task { await store.delete(task.id) } })
        return actions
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
            Button("Backlog (No Date)") { setDue(nil) }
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
