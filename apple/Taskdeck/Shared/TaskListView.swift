import SwiftUI
import TaskdeckKit

/// The tasks in one view, with a quick-add field on top.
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
            QuickAddField(text: $quickAdd, focused: $quickAddFocused, prompt: prompt) { text in
                Task { await store.quickAdd(text, listID: targetList, defaultDue: view.defaultDue(today: DueDate(.now))) }
            }
            ForEach(sections) { section in
                Section {
                    ForEach(section.tasks) { task in
                        TaskRow(task: task, showList: !isListView)
                            .tag(task.id)
                            .contextMenu { menu(for: task) }
                            #if os(iOS)
                            .swipeActions(edge: .leading) {
                                Button { toggle(task) } label: {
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
                } header: {
                    if !section.title.isEmpty {
                        Text(section.title).foregroundStyle(section.id == "overdue" ? .red : .secondary)
                    }
                }
            }
        }
        .overlay {
            if sections.isEmpty { emptyState }
        }
        .navigationTitle(title)
        #if os(macOS)
        .navigationSplitViewColumnWidth(min: 300, ideal: 380)
        .onKeyPress(.space) {
            guard let id = selection, let task = store.task(id) else { return .ignored }
            toggle(task)
            return .handled
        }
        .onDeleteCommand {
            if let id = selection { Task { await store.delete(id) } }
        }
        #endif
        .toolbar {
            ToolbarItem {
                Toggle(isOn: $showCompleted) {
                    Label("Show Completed", systemImage: showCompleted ? "checkmark.circle.fill" : "checkmark.circle")
                }
                .disabled(view.isByDate)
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

    /// The list quick add files into: this list, or the default one.
    private var targetList: String? {
        if case .list(let id) = view { id } else { nil }
    }

    private var title: String {
        switch view {
        case .today, .tomorrow, .week, .upcoming: view.title
        case .list(let id): store.list(id)?.name ?? "List"
        case .project(let id): store.project(id)?.name ?? "Project"
        case .category(let id): store.category(id)?.name ?? "Category"
        }
    }

    private var prompt: String {
        switch view {
        case .today, .week: "Add a task due today… (@fri, !2, #proj/x)"
        case .tomorrow: "Add a task due tomorrow… (@fri, !2, #proj/x)"
        default: "Add a task… (@fri, @09:30, !2, #proj/x, #tag)"
        }
    }

    @ViewBuilder
    private var emptyState: some View {
        switch view {
        case .today: ContentUnavailableView("Nothing due", systemImage: "sun.max", description: Text("Tasks due today or overdue show here."))
        case .tomorrow: ContentUnavailableView("Nothing due tomorrow", systemImage: "sunrise", description: Text("Tasks due tomorrow show here."))
        case .week: ContentUnavailableView("A clear week", systemImage: "calendar.day.timeline.left", description: Text("Tasks due in the next seven days, and overdue ones, show here."))
        case .upcoming: ContentUnavailableView("Nothing upcoming", systemImage: "calendar", description: Text("Tasks with a future due date show here."))
        default: ContentUnavailableView("No open tasks", systemImage: "checkmark.circle")
        }
    }

    @ViewBuilder
    private func menu(for task: TaskItem) -> some View {
        Button(task.isDone ? "Mark as Open" : "Mark as Done") { toggle(task) }
        if task.recurrence != nil && !task.isDone {
            Button("Skip This One") { Task { await store.skip(task.id) } }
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
            Button("Today") { setDue(task, DueDate(.now)) }
            Button("Tomorrow") { setDue(task, DueDate(.now).adding(days: 1)) }
            Button("Next Week") { setDue(task, DueDate(.now).adding(days: 7)) }
            Button("No Date") { setDue(task, nil) }
        }
        Divider()
        Button("Delete", role: .destructive) { Task { await store.delete(task.id) } }
    }

    private func toggle(_ task: TaskItem) {
        Task { await store.setDone(task.id, !task.isDone) }
    }

    private func setDue(_ task: TaskItem, _ date: DueDate?) {
        var edited = task
        edited.dueDate = date
        if date == nil { edited.dueTime = nil }
        Task { await store.save(edited) }
    }
}

/// A one-line field that adds a task on Return, with a button to say it instead.
struct QuickAddField: View {
    @Binding var text: String
    var focused: FocusState<Bool>.Binding
    let prompt: String
    let submit: (String) -> Void

    var body: some View {
        HStack(spacing: 8) {
            Image(systemName: "plus.circle.fill").foregroundStyle(.tint).imageScale(.large)
            TextField(prompt, text: $text)
                .textFieldStyle(.plain)
                .focused(focused)
                .onSubmit {
                    let line = text.trimmingCharacters(in: .whitespaces)
                    guard !line.isEmpty else { return }
                    submit(line)
                    text = ""
                    focused.wrappedValue = true
                }
            Button { DictationRequest.shared.request() } label: {
                Label("Dictate a Task", systemImage: "mic")
                    .labelStyle(.iconOnly)
            }
            .buttonStyle(.borderless)
            .help("Dictate a task")
        }
        .padding(.vertical, 4)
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
