import SwiftUI
import TaskdeckKit

/// Edits one task. Changes save shortly after you stop typing, and when you leave.
struct TaskDetailView: View {
    @Environment(TaskdeckStore.self) private var store
    let taskID: String
    @Binding var selection: String?
    @State private var draft: TaskItem?
    @State private var tagsText = ""
    @State private var newSubtask = ""

    var body: some View {
        Form {
            if let binding = Binding($draft) {
                fields(binding)
            }
        }
        .formStyle(.grouped)
        .navigationTitle(draft?.title ?? "Task")
        #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
        #endif
        .syncStatusToolbar()
        .onAppear(perform: load)
        .onChange(of: store.task(taskID)) { _, latest in
            // Take the server's version unless this view holds unsaved edits.
            if let latest, let draft, !hasEdits(draft) { self.draft = latest; tagsText = Self.tagsText(latest.tags) }
        }
        .task(id: draft) {
            guard let draft, hasEdits(draft) else { return }
            try? await Task.sleep(for: .milliseconds(800))
            guard !Task.isCancelled else { return }
            await store.save(draft)
        }
        .onDisappear {
            if let draft, hasEdits(draft) { Task { await store.save(draft) } }
        }
    }

    @ViewBuilder
    private func fields(_ task: Binding<TaskItem>) -> some View {
        Section {
            TextField("Title", text: task.title, axis: .vertical)
                .font(.title3.weight(.semibold))
            TextField("Notes", text: task.notes, axis: .vertical)
                .lineLimit(3...12)
        }

        Section("When") {
            Toggle("Due date", isOn: Binding(
                get: { task.wrappedValue.dueDate != nil },
                set: { on in
                    task.wrappedValue.dueDate = on ? DueDate(.now) : nil
                    if !on { task.wrappedValue.dueTime = nil }
                }
            ))
            if let due = task.wrappedValue.dueDate {
                DatePicker("Date", selection: Binding(
                    get: { due.startOfDay() },
                    set: { task.wrappedValue.dueDate = DueDate($0) }
                ), displayedComponents: .date)
                Toggle("Time", isOn: Binding(
                    get: { task.wrappedValue.dueTime != nil },
                    set: { task.wrappedValue.dueTime = $0 ? DueTime(hour: 9, minute: 0) : nil }
                ))
                if let time = task.wrappedValue.dueTime {
                    DatePicker("At", selection: Binding(
                        get: { due.at(time) },
                        set: { task.wrappedValue.dueTime = DueTime($0) }
                    ), displayedComponents: .hourAndMinute)
                }
            }
            Toggle("Remind me", isOn: Binding(
                get: { task.wrappedValue.remindAt != nil },
                set: { task.wrappedValue.remindAt = $0 ? defaultReminder(for: task.wrappedValue) : nil }
            ))
            if let remindAt = task.wrappedValue.remindAt {
                DatePicker("Remind at", selection: Binding(
                    get: { remindAt },
                    set: { task.wrappedValue.remindAt = $0 }
                ))
                if remindAt < .now && !task.wrappedValue.isDone {
                    Text("This time has passed.").font(.caption).foregroundStyle(.secondary)
                }
            }
        }

        Section("Details") {
            Picker("Priority", selection: task.priority) {
                ForEach(0..<4) { Text(Priority.names[$0]).tag($0) }
            }
            if task.wrappedValue.parentID == nil {
                Picker("List", selection: task.listID) {
                    ForEach(store.snapshot.sortedLists) { Text($0.name).tag($0.id) }
                }
            }
            Picker("Project", selection: task.projectID) {
                Text("None").tag(String?.none)
                ForEach(store.snapshot.activeProjects) { Text($0.name).tag(Optional($0.id)) }
            }
            Picker("Category", selection: task.categoryID) {
                Text("None").tag(String?.none)
                ForEach(store.snapshot.sortedCategories) { Text($0.name).tag(Optional($0.id)) }
            }
            TextField("Tags", text: $tagsText, prompt: Text("errand, waiting"))
                .onSubmit { task.wrappedValue.tags = Self.parseTags(tagsText) }
                .onChange(of: tagsText) { task.wrappedValue.tags = Self.parseTags(tagsText) }
                #if os(iOS)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                #endif
        }

        if task.wrappedValue.parentID == nil {
            Section("Subtasks") {
                ForEach(store.snapshot.subtasks(of: taskID, includeDone: true)) { subtask in
                    TaskRow(task: subtask)
                }
                TextField("Add a subtask", text: $newSubtask)
                    .onSubmit {
                        var draft = TaskDraft(title: newSubtask)
                        draft.parentID = taskID
                        newSubtask = ""
                        Task { await store.add(draft) }
                    }
            }
        }

        Section {
            Button(task.wrappedValue.isDone ? "Mark as Open" : "Mark as Done") {
                task.wrappedValue.isDone.toggle()
            }
            Button("Delete Task", role: .destructive) {
                selection = nil
                Task { await store.delete(taskID) }
            }
        } footer: {
            Text("Created by \(task.wrappedValue.createdBy) · \(task.wrappedValue.createdAt.formatted(date: .abbreviated, time: .shortened))")
        }
    }

    private func load() {
        draft = store.task(taskID)
        tagsText = Self.tagsText(draft?.tags ?? [])
    }

    private func hasEdits(_ draft: TaskItem) -> Bool {
        guard let saved = store.task(taskID) else { return false }
        return draft != saved
    }

    /// The due time if there is one, else 9:00 on the due date, else an hour from now.
    private func defaultReminder(for task: TaskItem) -> Date {
        if let due = task.dueDate {
            let candidate = due.at(task.dueTime ?? DueTime(hour: 9, minute: 0)!)
            if candidate > .now { return candidate }
        }
        let inAnHour = Date.now.addingTimeInterval(3600)
        return Calendar.current.date(bySetting: .second, value: 0, of: inAnHour) ?? inAnHour
    }

    static func tagsText(_ tags: [String]) -> String { tags.joined(separator: ", ") }

    /// Splits on commas and spaces, lowercases, and keeps valid slugs once each.
    static func parseTags(_ text: String) -> [String] {
        var seen: [String] = []
        for raw in text.lowercased().split(whereSeparator: { $0 == "," || $0 == " " }) {
            let tag = raw.trimmingCharacters(in: CharacterSet(charactersIn: "#"))
            let valid = !tag.isEmpty && tag.allSatisfy { $0.isLetter && $0.isASCII || $0.isNumber && $0.isASCII || $0 == "-" }
                && !tag.hasPrefix("-") && !tag.hasSuffix("-") && !tag.contains("--")
            if valid && !seen.contains(tag) { seen.append(tag) }
        }
        return seen
    }
}
