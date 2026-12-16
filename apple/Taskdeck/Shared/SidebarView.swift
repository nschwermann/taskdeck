import SwiftUI
import TaskdeckKit

struct SidebarView: View {
    @Environment(TaskdeckStore.self) private var store
    @FocusedValue(\.newTaskAction) private var newTask
    @Binding var selection: SmartView?
    @State private var addingList = false
    @State private var newListName = ""
    @State private var addingTemplate = false
    @State private var newTemplateName = ""
    #if os(iOS)
    @State private var showSettings = false
    #endif

    var body: some View {
        List(selection: $selection) {
            #if os(macOS)
            Button {
                if let newTask { newTask() } else { selection = .today }
            } label: {
                Label {
                    Text("Add task").font(.system(size: 13.5, weight: .semibold))
                } icon: {
                    Image(systemName: "plus.circle.fill").font(.system(size: 16))
                }
                .foregroundStyle(.tint)
            }
            .buttonStyle(.plain)
            .padding(.vertical, 4)
            .help("Add a task (⌘N)")
            #endif
            Section {
                ForEach([SmartView.today, .tomorrow, .week], id: \.self) { view in
                    row(view, title: view.title, count: count(view))
                }
                row(.upcoming, title: "Upcoming", count: nil)
                row(.calendar, title: "Calendar", count: nil)
            }
            Section("Lists") {
                ForEach(store.snapshot.sortedLists) { list in
                    row(.list(list.id), title: list.name, count: count(.list(list.id)))
                        .contextMenu {
                            Button("Make Template") { setTemplate(list, true) }
                                .disabled(store.snapshot.sortedLists.count < 2)
                        }
                }
                if addingList {
                    TextField("New list", text: $newListName)
                        .onSubmit {
                            let name = newListName
                            addingList = false
                            newListName = ""
                            Task { if let list = await store.addList(named: name) { selection = .list(list.id) } }
                        }
                } else {
                    Button { addingList = true } label: { Label("Add List", systemImage: "plus") }
                        .buttonStyle(.borderless)
                        .foregroundStyle(.secondary)
                }
            }
            Section("Templates") {
                ForEach(store.snapshot.sortedTemplates) { list in
                    NavigationLink(value: SmartView.list(list.id)) {
                        Label {
                            Text(list.name)
                        } icon: {
                            Image(systemName: list.recurrence == nil ? "doc.on.doc" : "repeat").foregroundStyle(.purple)
                        }
                    }
                    .draggable(DragPayload.template(list.id).text) { DragPreview(title: list.name) }
                    .help(list.recurrence.map { "Routine: \($0). Drag onto the calendar to add it now too." } ?? "Drag onto the calendar or a day to copy its tasks there.")
                    .contextMenu {
                        Button("Add to Today") { Task { await store.apply(template: list.id, on: DueDate(.now)) } }
                        Button("Make Regular List") { setTemplate(list, false) }
                    }
                }
                if addingTemplate {
                    TextField("New template", text: $newTemplateName)
                        .onSubmit {
                            let name = newTemplateName
                            addingTemplate = false
                            newTemplateName = ""
                            Task { if let list = await store.addList(named: name, template: true) { selection = .list(list.id) } }
                        }
                } else {
                    Button { addingTemplate = true } label: { Label("Add Template", systemImage: "plus") }
                        .buttonStyle(.borderless)
                        .foregroundStyle(.secondary)
                }
            }
            if !store.snapshot.activeProjects.isEmpty {
                Section("Projects") {
                    ForEach(store.snapshot.activeProjects) { project in
                        row(.project(project.id), title: project.name, count: count(.project(project.id)), tint: project.color.color)
                    }
                }
            }
            if !store.snapshot.sortedCategories.isEmpty {
                Section("Categories") {
                    ForEach(store.snapshot.sortedCategories) { category in
                        row(.category(category.id), title: category.name, count: count(.category(category.id)), tint: category.color.color)
                    }
                }
            }
        }
        .navigationTitle("Taskdeck")
        #if os(macOS)
        .scrollContentBackground(.hidden)
        .background(Theme.sidebar)
        .navigationSplitViewColumnWidth(min: 200, ideal: 230)
        .safeAreaInset(edge: .bottom) {
            SyncStatusView()
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 14)
                .padding(.vertical, 8)
        }
        #else
        .syncStatusToolbar()
        #endif
        .refreshable { await store.sync() }
        #if os(iOS)
        .toolbar {
            Button { showSettings = true } label: { Label("Settings", systemImage: "gear") }
        }
        .sheet(isPresented: $showSettings) {
            NavigationStack {
                SettingsView()
                    .navigationTitle("Settings")
                    .toolbar { Button("Done") { showSettings = false } }
            }
        }
        #endif
    }

    private func setTemplate(_ list: TaskList, _ isTemplate: Bool) {
        var edited = list
        edited.isTemplate = isTemplate
        if !isTemplate {
            edited.recurrence = nil
            edited.startTime = nil
        }
        Task { await store.save(edited) }
    }

    private func count(_ view: SmartView) -> Int {
        store.snapshot.openCount(for: view, today: DueDate(.now))
    }

    private func row(_ view: SmartView, title: String, count: Int?, tint: Color? = nil) -> some View {
        NavigationLink(value: view) {
            Label {
                Text(title)
            } icon: {
                Image(systemName: view.symbol).foregroundStyle(tint ?? .accentColor)
            }
            .badge(count ?? 0)
        }
        .dropDestination(for: String.self) { items, _ in drop(items, on: view) }
    }

    /// A task dropped on Today or Tomorrow becomes due then; on a list, it
    /// moves there; on a project or category, it joins it.
    private func drop(_ items: [String], on view: SmartView) -> Bool {
        guard case .task(let id)? = items.lazy.compactMap(DragPayload.init).first, var task = store.task(id) else { return false }
        let today = DueDate(.now)
        switch view {
        case .today, .week: task.dueDate = today
        case .tomorrow: task.dueDate = today.adding(days: 1)
        case .list(let listID):
            guard task.parentID == nil else { return false }
            task.listID = listID
        case .project(let projectID): task.projectID = projectID
        case .category(let categoryID): task.categoryID = categoryID
        case .upcoming, .calendar: return false
        }
        let edited = task
        Task { await store.save(edited) }
        return true
    }
}
