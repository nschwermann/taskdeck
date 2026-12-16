import SwiftUI
import TaskdeckKit

/// The top of a template's list: buttons to copy it onto a day, and the
/// routine settings that copy it by themselves.
struct TemplateHeader: View {
    @Environment(TaskdeckStore.self) private var store
    let list: TaskList
    @State private var customRule = ""
    @State private var editingCustom = false
    @State private var added: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("A template is an outline of tasks. Copy it onto a day, or drag it from the sidebar onto the calendar to lay its tasks out from that time.")
                .font(.callout)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            HStack {
                Button("Add to Today") { add(on: DueDate(.now)) }
                Button("Add to Tomorrow") { add(on: DueDate(.now).adding(days: 1)) }
                if let added { Text(added).font(.caption).foregroundStyle(.secondary) }
            }
            Divider()
            routine
        }
        .padding(.vertical, 6)
    }

    // MARK: Routine

    @ViewBuilder
    private var routine: some View {
        Picker("Routine", selection: Binding(get: { choice }, set: pick)) {
            Text("Doesn't repeat").tag("")
            ForEach(Self.rules, id: \.rule) { Text($0.title).tag($0.rule) }
            if let rule = list.recurrence, !Self.rules.contains(where: { $0.rule == rule }) {
                Text(rule.capitalizedFirst).tag(rule)
            }
            Divider()
            Text("Custom…").tag(Self.custom)
        }
        if editingCustom {
            TextField("Repeat rule", text: $customRule, prompt: Text("every week on mon,thu"))
                .onSubmit {
                    editingCustom = false
                    let rule = customRule.trimmingCharacters(in: .whitespaces)
                    save { $0.recurrence = rule.isEmpty ? nil : rule }
                }
        }
        if list.recurrence != nil {
            Toggle("Set time aside", isOn: Binding(
                get: { list.startTime != nil },
                set: { on in save { $0.startTime = on ? DueTime(hour: 8, minute: 0) : nil } }
            ))
            if let start = list.startTime {
                DatePicker("Starting at", selection: Binding(
                    get: { DueDate(.now).at(start) },
                    set: { date in save { $0.startTime = DueTime(date) } }
                ), displayedComponents: .hourAndMinute)
            }
            Text(summary).font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
        }
    }

    private static let custom = "\u{0}custom"

    private static let rules: [(title: String, rule: String)] = [
        ("Every day", "every day"),
        ("Every weekday (Mon–Fri)", "every weekday"),
        ("Every weekend", "every week on sat,sun"),
        ("Every Monday", "every week on mon"),
        ("Every Friday", "every week on fri"),
        ("Every Sunday", "every week on sun"),
    ]

    private var choice: String { editingCustom ? Self.custom : list.recurrence ?? "" }

    private func pick(_ value: String) {
        if value == Self.custom {
            customRule = list.recurrence ?? ""
            editingCustom = true
            return
        }
        editingCustom = false
        save { $0.recurrence = value.isEmpty ? nil : value }
    }

    /// "Next run: tomorrow. Each run copies the tasks into the inbox and
    /// removes the last run's unfinished ones."
    private var summary: String {
        let next = list.nextRun.map { day -> String in
            let label = day.label()
            return ["Today", "Tomorrow"].contains(label) ? "Next run: \(label.lowercased()). " : "Next run: \(label). "
        } ?? ""
        return next + "Each run copies these tasks into your first list and removes the last run's unfinished copies."
    }

    /// Saves a change to the routine. A list that stops repeating loses its
    /// start time too, since only a routine has one.
    private func save(_ change: (inout TaskList) -> Void) {
        var edited = list
        change(&edited)
        if edited.recurrence == nil { edited.startTime = nil }
        Task { await store.save(edited) }
    }

    private func add(on day: DueDate) {
        Task {
            guard let copies = await store.apply(template: list.id, on: day) else { return }
            let count = copies.filter { $0.parentID == nil }.count
            added = "Added \(count) \(count == 1 ? "task" : "tasks") to \(day.label().lowercased())."
        }
    }
}

extension String {
    var capitalizedFirst: String { prefix(1).uppercased() + dropFirst() }
}
