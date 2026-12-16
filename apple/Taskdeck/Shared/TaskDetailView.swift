import SwiftUI
import TaskdeckKit

/// Edits one task, in the modal. Changes save shortly after you stop typing,
/// and when it closes.
struct TaskDetailView: View {
    @Environment(TaskdeckStore.self) private var store
    @Environment(AgendaStore.self) private var agenda
    let taskID: String
    let close: () -> Void

    static let lengths = [15, 30, 45, 60, 90, 120, 180, 240]

    /// "45 min", "1 h", "1 h 30 min"
    static func lengthLabel(_ minutes: Int) -> String {
        if minutes < 60 { return "\(minutes) min" }
        return minutes % 60 == 0 ? "\(minutes / 60) h" : "\(minutes / 60) h \(minutes % 60) min"
    }
    @State private var draft: TaskItem?
    @State private var tagsText = ""
    @State private var newSubtask = ""
    /// The version last loaded or sent. The server may change a task as it
    /// saves it (a new repeat rule moves the due date to a day it names), so
    /// a draft that still matches this takes the server's version.
    @State private var lastSaved: TaskItem?
    /// True while the Repeat picker shows the free-text rule field.
    @State private var customRepeat = false
    @State private var customRule = ""
    @FocusState private var subtaskFocused: Bool

    var body: some View {
        Group {
            if let binding = Binding($draft) {
                #if os(macOS)
                VStack(spacing: 0) {
                    bar(binding)
                    HStack(spacing: 0) {
                        ScrollView { main(binding).padding(24) }
                            .frame(maxWidth: .infinity)
                        Rectangle().fill(Theme.hairline).frame(width: 1)
                        Form { side(binding) }
                            .formStyle(.grouped)
                            .scrollContentBackground(.hidden)
                            .background(Theme.sidebar)
                            .frame(width: 310)
                    }
                }
                #else
                Form { fields(binding) }
                    .formStyle(.grouped)
                    .navigationTitle(binding.wrappedValue.title)
                    .navigationBarTitleDisplayMode(.inline)
                    .toolbar { Button("Done", action: close) }
                #endif
            } else {
                // Something for onAppear to load the task from.
                Color.clear.frame(width: 1, height: 1)
            }
        }
        .onAppear(perform: load)
        .onChange(of: store.task(taskID)) { _, latest in
            // Take the server's version unless this view holds unsaved edits.
            if let latest, let draft, draft == lastSaved || !hasEdits(draft) {
                self.draft = latest
                lastSaved = latest
                tagsText = Self.tagsText(latest.tags)
            }
        }
        .task(id: draft) {
            guard let draft, hasEdits(draft) else { return }
            try? await Task.sleep(for: .milliseconds(800))
            guard !Task.isCancelled else { return }
            lastSaved = draft
            await store.save(draft)
        }
        .onDisappear {
            if let draft, hasEdits(draft) { Task { await store.save(draft) } }
        }
    }

    // MARK: Mac layout

    /// Where the task lives, and what can be done to it.
    private func bar(_ task: Binding<TaskItem>) -> some View {
        let item = task.wrappedValue
        return ModalBar(close: close) {
            HStack(spacing: 5) {
                if let parent = item.parentID.flatMap(store.task) {
                    Image(systemName: "arrow.turn.left.up")
                    Text(parent.title).lineLimit(1)
                } else if let list = store.list(item.listID) {
                    Image(systemName: list.isTemplate ? "doc.on.doc" : "tray")
                    Text(list.name).lineLimit(1)
                }
                if let project = store.project(item.projectID) {
                    Text("/")
                    Circle().fill(project.color.color).frame(width: 7, height: 7)
                    Text(project.name).lineLimit(1)
                }
            }
        } actions: {
            if !item.isDone {
                Button { agenda.newBlock(on: item.dueDate, for: item) } label: { Label("Set Time Aside", systemImage: "calendar.badge.plus") }
                    .help("Set time aside")
            }
            Menu {
                if item.recurrence != nil && !item.isDone {
                    Button("Skip This One") { Task { await store.skip(taskID) } }
                }
                Button(item.isDone ? "Mark as Open" : "Mark as Done") { task.wrappedValue.isDone.toggle() }
                Divider()
                Button("Delete Task", role: .destructive) {
                    close()
                    Task { await store.delete(taskID) }
                }
            } label: {
                Label("More", systemImage: "ellipsis")
            }
            .menuIndicator(.hidden)
            .fixedSize()
            .help("More")
        }
    }

    /// The title, notes and subtasks.
    private func main(_ task: Binding<TaskItem>) -> some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack(alignment: .firstTextBaseline, spacing: 12) {
                TaskCheckbox(isDone: task.wrappedValue.isDone, priority: task.wrappedValue.priority, size: 20) {
                    if task.wrappedValue.recurrence != nil && !task.wrappedValue.isDone {
                        Task { await store.setDone(taskID, true) }
                    } else {
                        task.wrappedValue.isDone.toggle()
                    }
                }
                .alignmentGuide(.firstTextBaseline) { $0[VerticalAlignment.center] + 6 }
                TextField("Task name", text: task.title, axis: .vertical)
                    .textFieldStyle(.plain)
                    .font(.system(size: 20, weight: .semibold))
                    .strikethrough(task.wrappedValue.isDone)
            }
            HStack(alignment: .firstTextBaseline, spacing: 12) {
                Image(systemName: "text.alignleft").foregroundStyle(.tertiary).frame(width: 20)
                TextField("Notes", text: task.notes, axis: .vertical)
                    .textFieldStyle(.plain)
                    .lineLimit(3...30)
                    .foregroundStyle(.primary.opacity(0.85))
            }
            if task.wrappedValue.parentID == nil { subtasks }
            Spacer(minLength: 20)
            Text("Created by \(task.wrappedValue.createdBy) · \(task.wrappedValue.createdAt.formatted(date: .abbreviated, time: .shortened))")
                .font(.caption)
                .foregroundStyle(.tertiary)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private var subtasks: some View {
        let children = store.snapshot.subtasks(of: taskID, includeDone: true)
        let done = children.count { $0.isDone }
        return VStack(alignment: .leading, spacing: 0) {
            HStack {
                Text("Sub-tasks").font(Theme.sectionTitle)
                if !children.isEmpty { Text("\(done)/\(children.count)").font(Theme.sectionTitle).foregroundStyle(.secondary) }
            }
            .padding(.top, 10)
            .padding(.bottom, 6)
            ForEach(children) { subtask in
                HStack(spacing: 10) {
                    TaskCheckbox(isDone: subtask.isDone, priority: subtask.priority, size: 16) {
                        Task { await store.setDone(subtask.id, !subtask.isDone) }
                    }
                    Text(subtask.title)
                        .strikethrough(subtask.isDone)
                        .foregroundStyle(subtask.isDone ? .secondary : .primary)
                    Spacer(minLength: 0)
                }
                .padding(.vertical, 7)
                .overlay(alignment: .bottom) { Rectangle().fill(Theme.hairline).frame(height: 1) }
                .contextMenu {
                    Button("Delete", role: .destructive) { Task { await store.delete(subtask.id) } }
                }
            }
            HStack(spacing: 10) {
                Image(systemName: "plus").foregroundStyle(.tint).frame(width: 16)
                TextField("Add sub-task", text: $newSubtask)
                    .textFieldStyle(.plain)
                    .focused($subtaskFocused)
                    .onSubmit(addSubtask)
            }
            .padding(.vertical, 8)
        }
    }

    private func addSubtask() {
        let title = newSubtask.trimmingCharacters(in: .whitespaces)
        guard !title.isEmpty else { return }
        var draft = TaskDraft(title: title)
        draft.parentID = taskID
        newSubtask = ""
        subtaskFocused = true
        Task { await store.add(draft) }
    }

    /// Dates, repeats, reminders and the rest, down the side.
    @ViewBuilder
    private func side(_ task: Binding<TaskItem>) -> some View {
        whenSection(task)
        timeAsideSection(task)
        detailsSection(task)
    }

    /// The whole task as one form, on iPhone.
    @ViewBuilder
    private func fields(_ task: Binding<TaskItem>) -> some View {
        Section {
            TextField("Title", text: task.title, axis: .vertical)
                .font(.title3.weight(.semibold))
            TextField("Notes", text: task.notes, axis: .vertical)
                .lineLimit(3...12)
        }
        whenSection(task)
        timeAsideSection(task)
        detailsSection(task)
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
            if task.wrappedValue.recurrence != nil && !task.wrappedValue.isDone {
                Button("Mark as Done") { Task { await store.setDone(taskID, true) } }
                Button("Skip This One") { Task { await store.skip(taskID) } }
            } else {
                Button(task.wrappedValue.isDone ? "Mark as Open" : "Mark as Done") {
                    task.wrappedValue.isDone.toggle()
                }
            }
            Button("Delete Task", role: .destructive) {
                close()
                Task { await store.delete(taskID) }
            }
        } footer: {
            Text("Created by \(task.wrappedValue.createdBy) · \(task.wrappedValue.createdAt.formatted(date: .abbreviated, time: .shortened))")
        }
    }

    @ViewBuilder
    private func whenSection(_ task: Binding<TaskItem>) -> some View {
        Section("When") {
            Toggle("Due date", isOn: Binding(
                get: { task.wrappedValue.dueDate != nil },
                set: { on in
                    task.wrappedValue.dueDate = on ? DueDate(.now) : nil
                    // The server ends the series along with the date.
                    if !on { task.wrappedValue.dueTime = nil; task.wrappedValue.recurrence = nil }
                    task.wrappedValue.followDueTime()
                }
            ))
            if let due = task.wrappedValue.dueDate {
                DatePicker("Date", selection: Binding(
                    get: { due.startOfDay() },
                    set: { task.wrappedValue.dueDate = DueDate($0); task.wrappedValue.followDueTime() }
                ), displayedComponents: .date)
                Toggle("Time", isOn: Binding(
                    get: { task.wrappedValue.dueTime != nil },
                    set: { on in
                        task.wrappedValue.dueTime = on ? DueTime(hour: 9, minute: 0) : nil
                        // Like the server: a task that gains a time is reminded at it.
                        if on, task.wrappedValue.remindAt == nil { task.wrappedValue.remindBefore = 0 }
                        task.wrappedValue.followDueTime()
                    }
                ))
                if let time = task.wrappedValue.dueTime {
                    DatePicker("At", selection: Binding(
                        get: { due.at(time) },
                        set: { task.wrappedValue.dueTime = DueTime($0); task.wrappedValue.followDueTime() }
                    ), displayedComponents: .hourAndMinute)
                }
            }
            if task.wrappedValue.parentID == nil {
                repeatPicker(task)
            }
            reminderPicker(task)
        }

    }

    @ViewBuilder
    private func timeAsideSection(_ task: Binding<TaskItem>) -> some View {
        if !task.wrappedValue.isDone {
            Section("Time Set Aside") {
                let blocks = agenda.blocks(for: taskID)
                ForEach(blocks.prefix(5)) { block in
                    LabeledContent(block.date.label(), value: block.timeLabel)
                }
                if blocks.count > 5 {
                    Text("and \(blocks.count - 5) more in the next eight weeks").font(.caption).foregroundStyle(.secondary)
                }
                Button("Set Time Aside…") { agenda.newBlock(on: task.wrappedValue.dueDate, for: task.wrappedValue) }
            }
        }

    }

    @ViewBuilder
    private func detailsSection(_ task: Binding<TaskItem>) -> some View {
        Section("Details") {
            Picker("Priority", selection: task.priority) {
                ForEach(0..<4) { Text(Priority.names[$0]).tag($0) }
            }
            Picker("Length", selection: task.minutes) {
                Text("None").tag(Int?.none)
                ForEach(Self.lengths, id: \.self) { Text(Self.lengthLabel($0)).tag(Optional($0)) }
                if let minutes = task.wrappedValue.minutes, !Self.lengths.contains(minutes) {
                    Text(Self.lengthLabel(minutes)).tag(Optional(minutes))
                }
            }
            .help("How long it should take: time set aside for it by dragging lasts this long")
            if task.wrappedValue.parentID == nil {
                Picker("List", selection: task.listID) {
                    ForEach(store.snapshot.sortedLists) { Text($0.name).tag($0.id) }
                    if let own = store.list(task.wrappedValue.listID), own.isTemplate {
                        Text("\(own.name) (template)").tag(own.id)
                    }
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

    }

    @ViewBuilder
    private func repeatPicker(_ task: Binding<TaskItem>) -> some View {
        let rule = task.wrappedValue.recurrence
        let presets = RepeatOption.presets(for: task.wrappedValue.dueDate ?? DueDate(.now))
        Picker("Repeat", selection: Binding<RepeatChoice>(
            get: { customRepeat ? .custom : rule.map(RepeatChoice.rule) ?? .never },
            set: { choice in
                switch choice {
                case .never:
                    customRepeat = false
                    task.wrappedValue.recurrence = nil
                case .rule(let rule):
                    customRepeat = false
                    task.wrappedValue.recurrence = rule
                case .custom:
                    customRule = rule ?? ""
                    customRepeat = true
                }
            }
        )) {
            Text("Never").tag(RepeatChoice.never)
            ForEach(presets) { Text($0.title).tag(RepeatChoice.rule($0.rule)) }
            if let rule, !presets.contains(where: { $0.rule == rule }) {
                Text(rule.prefix(1).uppercased() + rule.dropFirst()).tag(RepeatChoice.rule(rule))
            }
            Text("Custom…").tag(RepeatChoice.custom)
        }
        if customRepeat {
            TextField("Rule", text: $customRule, prompt: Text("every mon,wed or every month on last fri"))
                .onSubmit {
                    let typed = customRule.trimmingCharacters(in: .whitespaces)
                    customRepeat = false
                    task.wrappedValue.recurrence = typed.isEmpty ? nil : typed
                }
                #if os(iOS)
                .textInputAutocapitalization(.never)
                #endif
        }
        if rule != nil, let next = task.wrappedValue.nextDueDate {
            Text("Then \(next.label())").font(.caption).foregroundStyle(.secondary)
        }
    }

    @ViewBuilder
    private func reminderPicker(_ task: Binding<TaskItem>) -> some View {
        let item = task.wrappedValue
        Picker("Reminder", selection: Binding<ReminderChoice>(
            get: {
                if let minutes = item.remindBefore { return .before(minutes) }
                return item.remindAt == nil ? .none : .custom
            },
            set: { choice in
                switch choice {
                case .none:
                    task.wrappedValue.remindBefore = nil
                    task.wrappedValue.remindAt = nil
                case .before(let minutes):
                    task.wrappedValue.remindBefore = minutes
                    task.wrappedValue.followDueTime()
                case .custom:
                    let start = item.remindAt ?? defaultReminder(for: item)
                    task.wrappedValue.remindBefore = nil
                    task.wrappedValue.remindAt = start
                }
            }
        )) {
            Text("None").tag(ReminderChoice.none)
            if item.dueTime != nil {
                ForEach(ReminderOption.presets, id: \.self) {
                    Text(ReminderOption.label(minutes: $0)).tag(ReminderChoice.before($0))
                }
                if let minutes = item.remindBefore, !ReminderOption.presets.contains(minutes) {
                    Text(ReminderOption.label(minutes: minutes)).tag(ReminderChoice.before(minutes))
                }
            }
            Text("Custom…").tag(ReminderChoice.custom)
        }
        if item.remindBefore == nil, let remindAt = item.remindAt {
            DatePicker("Remind at", selection: Binding(
                get: { remindAt },
                set: { task.wrappedValue.remindAt = $0 }
            ))
        }
        if let remindAt = item.remindAt, !item.isDone {
            Text(remindAt < .now ? "This time has passed." : "Alert \(remindAt.formatted(date: .abbreviated, time: .shortened))")
                .font(.caption).foregroundStyle(.secondary)
        }
    }

    private func load() {
        draft = store.task(taskID)
        lastSaved = draft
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

    /// What the Reminder picker holds: none, minutes before the due time, or a
    /// fixed time.
    private enum ReminderChoice: Hashable {
        case none
        case before(Int)
        case custom
    }

    /// What the Repeat picker holds: no rule, a rule, or the free-text field.
    private enum RepeatChoice: Hashable {
        case never
        case rule(String)
        case custom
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
