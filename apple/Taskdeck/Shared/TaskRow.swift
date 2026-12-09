import SwiftUI
import TaskdeckKit

/// One task: a checkbox, the title, and a line of details.
struct TaskRow: View {
    @Environment(TaskdeckStore.self) private var store
    let task: TaskItem
    var showList = false

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            Button {
                Task { await store.setDone(task.id, !task.isDone) }
            } label: {
                Image(systemName: task.isDone ? "checkmark.circle.fill" : "circle")
                    .foregroundStyle(task.isDone ? AnyShapeStyle(.tint) : AnyShapeStyle(priorityColor))
                    .imageScale(.large)
                    .contentTransition(.symbolEffect(.replace))
            }
            .buttonStyle(.borderless)
            .accessibilityLabel(task.isDone ? "Mark as open" : "Mark as done")

            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 4) {
                    if task.priority > 0 {
                        Text(Priority.marks(task.priority)).foregroundStyle(priorityColor).fontWeight(.bold)
                    }
                    Text(task.title)
                        .strikethrough(task.isDone)
                        .foregroundStyle(task.isDone ? .secondary : .primary)
                }
                details
            }
        }
        .padding(.leading, task.parentID == nil ? 0 : 24)
        .padding(.vertical, 2)
    }

    @ViewBuilder
    private var details: some View {
        let today = DueDate(.now)
        let project = store.project(task.projectID)
        let hasNotes = !task.notes.isEmpty
        if task.dueDate != nil || task.remindAt != nil || project != nil || !task.tags.isEmpty || hasNotes || showList {
            HStack(spacing: 10) {
                if let due = task.dueDate {
                    Label {
                        Text(due.label(today: today) + (task.dueTime.map { " " + $0.label } ?? ""))
                    } icon: {
                        Image(systemName: task.recurrence == nil ? "calendar" : "repeat")
                            .accessibilityLabel(task.recurrence.map { "Repeats \($0)" } ?? "Due")
                    }
                    .foregroundStyle(task.isOverdue(today: today) ? .red : .secondary)
                }
                if task.remindAt != nil {
                    Image(systemName: "bell").foregroundStyle(.secondary).accessibilityLabel("Has a reminder")
                }
                if let project {
                    Label(project.name, systemImage: "folder").foregroundStyle(project.color.color)
                }
                if showList, let list = store.list(task.listID) {
                    Label(list.name, systemImage: "list.bullet").foregroundStyle(.secondary)
                }
                if !task.tags.isEmpty {
                    Text(task.tags.map { "#" + $0 }.joined(separator: " ")).foregroundStyle(.secondary)
                }
                if hasNotes {
                    Image(systemName: "note.text").foregroundStyle(.tertiary).accessibilityLabel("Has notes")
                }
            }
            .font(.caption)
            .labelStyle(CompactLabelStyle())
            .lineLimit(1)
        }
    }

    private var priorityColor: Color {
        switch task.priority {
        case 3: .red
        case 2: .orange
        case 1: .blue
        default: .secondary
        }
    }
}

/// An icon and title with less space between them than the default.
struct CompactLabelStyle: LabelStyle {
    func makeBody(configuration: Configuration) -> some View {
        HStack(spacing: 3) {
            configuration.icon
            configuration.title
        }
    }
}
