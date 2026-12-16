import SwiftUI
import TaskdeckKit

/// One task: a round checkbox tinted by priority, the title, and a line of
/// details, with where it lives on the right.
struct TaskRow: View {
    @Environment(TaskdeckStore.self) private var store
    let task: TaskItem
    var showList = false
    /// Smaller type, for the menu bar.
    var compact = false

    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            TaskCheckbox(isDone: task.isDone, priority: task.priority, size: compact ? 15 : 18) {
                Task { await store.setDone(task.id, !task.isDone) }
            }
            .padding(.top, 1)
            VStack(alignment: .leading, spacing: 4) {
                Text(task.title)
                    .font(compact ? .callout : Theme.rowTitle)
                    .strikethrough(task.isDone)
                    .foregroundStyle(task.isDone ? .secondary : .primary)
                    .lineLimit(compact ? 1 : 3)
                details
            }
            Spacer(minLength: 8)
            if showList, !compact, let list = store.list(task.listID) {
                HStack(spacing: 4) {
                    Text(list.name)
                    Image(systemName: list.isTemplate ? "doc.on.doc" : "tray")
                }
                .font(Theme.meta)
                .foregroundStyle(.secondary)
                .padding(.top, 2)
                .lineLimit(1)
            }
        }
        .padding(.leading, task.parentID == nil ? 0 : 28)
        .padding(.vertical, compact ? 4 : 9)
        // The category's notch sits in the margin, so titles stay lined up.
        .overlay(alignment: .leading) {
            if !compact {
                CategoryNotch(categoryID: task.categoryID, height: 26)
                    .offset(x: task.parentID == nil ? -11 : 17)
            }
        }
        .contentShape(Rectangle())
    }

    @ViewBuilder
    private var details: some View {
        let today = DueDate(.now)
        let project = store.project(task.projectID)
        let category = store.category(task.categoryID)
        let hasNotes = !task.notes.isEmpty
        let subtasks = task.parentID == nil ? store.snapshot.subtasks(of: task.id, includeDone: true) : []
        if task.dueDate != nil || task.remindAt != nil || project != nil || category != nil || !task.tags.isEmpty || hasNotes || task.minutes != nil || !subtasks.isEmpty {
            HStack(spacing: 10) {
                if let due = task.dueDate {
                    HStack(spacing: 3) {
                        Image(systemName: "calendar")
                        Text(due.label(today: today) + (task.dueTime.map { " " + $0.label } ?? ""))
                        if task.recurrence != nil {
                            Image(systemName: "repeat").accessibilityLabel("Repeats \(task.recurrence ?? "")")
                        }
                    }
                    .foregroundStyle(task.isOverdue(today: today) ? Theme.alert : due == today ? Color.green : .secondary)
                }
                if let minutes = task.minutes {
                    HStack(spacing: 3) {
                        Image(systemName: "timer")
                        Text(TaskDetailView.lengthLabel(minutes))
                    }
                }
                if !subtasks.isEmpty {
                    HStack(spacing: 3) {
                        Image(systemName: "checklist")
                        Text("\(subtasks.count { $0.isDone })/\(subtasks.count)")
                    }
                }
                if task.remindAt != nil {
                    Image(systemName: "bell").accessibilityLabel("Has a reminder")
                }
                if hasNotes {
                    Image(systemName: "text.alignleft").accessibilityLabel("Has notes")
                }
                if let project {
                    HStack(spacing: 4) {
                        Circle().fill(project.color.color).frame(width: 7, height: 7)
                        Text(project.name)
                    }
                }
                if let category {
                    HStack(spacing: 3) {
                        Image(systemName: "tag.fill").foregroundStyle(category.color.color)
                        Text(category.name)
                    }
                }
                ForEach(task.tags, id: \.self) { tag in
                    Text("#" + tag).foregroundStyle(.tint)
                }
            }
            .font(Theme.meta)
            .foregroundStyle(.secondary)
            .lineLimit(1)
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
