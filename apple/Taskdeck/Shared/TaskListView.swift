import SwiftUI
import TaskdeckKit

/// The tasks in a list, project or category, with a quick-add field on top.
/// ``DayListView`` shows the views by date.
struct TaskListView: View {
    @Environment(TaskdeckStore.self) private var store
    let view: SmartView
    @Binding var selection: String?
    @AppStorage("showCompleted") private var showCompleted = false
    @FocusState private var quickAddFocused: Bool
    @State private var quickAdd = ""

    var body: some View {
        let sections = store.sections(for: view, showCompleted: showCompleted)
        List(selection: $selection) {
            if let template {
                TemplateHeader(list: template)
                    .selectionDisabled()
            }
            QuickAddField(store: store, text: $quickAdd, focused: $quickAddFocused, prompt: template == nil ? "Add a task… (tomorrow at 3pm, every mon, !2, #tag)" : "Add a step… (at 9am, !2, #tag)", list: targetList) { text, listID in
                Task { await store.quickAdd(text, listID: listID) }
            }
            ForEach(sections) { section in
                Section {
                    ForEach(section.tasks) { task in
                        TaskListRow(task: task, showList: !isListView)
                    }
                } header: {
                    if !section.title.isEmpty {
                        Text(section.title).foregroundStyle(section.id == "overdue" ? .red : .secondary)
                    }
                }
            }
        }
        .overlay {
            if sections.isEmpty && template == nil { ContentUnavailableView("No open tasks", systemImage: "checkmark.circle") }
        }
        .navigationTitle(title)
        #if os(macOS)
        .navigationSplitViewColumnWidth(min: 300, ideal: 380)
        .taskKeys(selection: selection)
        #endif
        .toolbar {
            ToolbarItem {
                Toggle(isOn: $showCompleted) {
                    Label("Show Completed", systemImage: showCompleted ? "checkmark.circle.fill" : "checkmark.circle")
                }
                .help("Show completed tasks")
            }
        }
        .refreshable { await store.sync() }
        .syncStatusToolbar()
        .focusedSceneValue(\.newTaskAction) { quickAddFocused = true }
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
