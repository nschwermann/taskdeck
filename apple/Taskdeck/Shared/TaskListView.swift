import SwiftUI
import TaskdeckKit

/// The tasks in a list, project or category, with a quick-add card on top.
/// ``DayListView`` shows the views by date.
struct TaskListView: View {
    @Environment(TaskdeckStore.self) private var store
    let view: SmartView
    @AppStorage("showCompleted") private var showCompleted = false
    @FocusState private var quickAddFocused: Bool
    @State private var folded: Set<String> = []

    var body: some View {
        let sections = store.sections(for: view, showCompleted: showCompleted)
        PageScroll {
            PageHeader(symbol: symbol, title: title, tint: tint, subtitle: subtitle(sections)) {
                Button { showCompleted.toggle() } label: {
                    Label(showCompleted ? "Hide Completed" : "Show Completed", systemImage: showCompleted ? "checkmark.circle.fill" : "checkmark.circle")
                }
                .buttonStyle(PillButtonStyle())
                .help(showCompleted ? "Hide completed tasks" : "Show completed tasks")
            }
            .padding(.bottom, 14)
            if let template {
                TemplateHeader(list: template)
                    .padding(14)
                    .card()
                    .padding(.bottom, 12)
            }
            QuickAddCard(prompt: template == nil ? "Add a task… (tomorrow at 3pm, every mon, !2, #tag)" : "Add a step… (at 9am, !2, #tag)", list: targetList, focused: $quickAddFocused)
                .padding(.bottom, 6)
            ForEach(sections) { section in
                if !section.title.isEmpty {
                    SectionHeader(
                        title: section.title,
                        detail: "\(section.tasks.count)",
                        tint: section.id == "overdue" ? Theme.alert : .primary,
                        isFolded: Binding(get: { folded.contains(section.id) }, set: { if $0 { folded.insert(section.id) } else { folded.remove(section.id) } })
                    )
                }
                if !folded.contains(section.id) {
                    ForEach(section.tasks) { task in
                        TaskListRow(task: task, showList: !isListView)
                    }
                }
            }
            if sections.isEmpty && template == nil {
                ContentUnavailableView("All clear", systemImage: "checkmark.circle", description: Text("No open tasks here."))
                    .padding(.top, 60)
            }
        }
        .navigationTitle(title)
        .hidesWindowTitle()
        .refreshable { await store.sync() }
        .syncStatusToolbar()
        .focusedSceneValue(\.newTaskAction) { quickAddFocused = true }
    }

    private func subtitle(_ sections: [TaskSection]) -> String? {
        let open = sections.reduce(0) { $0 + $1.tasks.count { !$0.isDone } }
        return open == 0 ? nil : open == 1 ? "1 open task" : "\(open) open tasks"
    }

    private var symbol: String {
        switch view {
        case .list(let id): store.list(id)?.isTemplate == true ? (store.list(id)?.recurrence == nil ? "doc.on.doc" : "repeat") : "tray"
        default: view.symbol
        }
    }

    private var tint: Color {
        switch view {
        case .project(let id): store.project(id)?.color.color ?? .accentColor
        case .category(let id): store.category(id)?.color.color ?? .accentColor
        case .list(let id): store.list(id)?.isTemplate == true ? .purple : .accentColor
        default: .accentColor
        }
    }

    private var isListView: Bool {
        if case .list = view { true } else { false }
    }

    /// The list, when it's a template.
    private var template: TaskList? {
        guard case .list(let id) = view, let list = store.list(id), list.isTemplate else { return nil }
        return list
    }

    /// The list quick add files into: this list, or the default one.
    private var targetList: String? {
        if case .list(let id) = view { id } else { nil }
    }

    private var title: String {
        switch view {
        case .today, .tomorrow, .week, .upcoming, .calendar: view.title
        case .list(let id): store.list(id)?.name ?? "List"
        case .project(let id): store.project(id)?.name ?? "Project"
        case .category(let id): store.category(id)?.name ?? "Category"
        }
    }
}

/// Lets the New Task command focus the quick-add field of the window in front.
struct NewTaskActionKey: FocusedValueKey {
    typealias Value = () -> Void
}

extension FocusedValues {
    var newTaskAction: (() -> Void)? {
        get { self[NewTaskActionKey.self] }
        set { self[NewTaskActionKey.self] = newValue }
    }
}
