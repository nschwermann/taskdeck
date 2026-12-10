import SwiftUI
import TaskdeckKit

/// Makes or changes a time block.
struct BlockEditor: View {
    @Environment(TaskdeckStore.self) private var store
    @Environment(AgendaStore.self) private var agenda
    @Environment(\.dismiss) private var dismiss
    let request: BlockRequest
    @State private var draft: BlockDraft
    @State private var error: String?
    @State private var isWorking = false

    private static let lengths = [15, 30, 45, 60, 90, 120, 180, 240, 360, 480]

    init(request: BlockRequest) {
        self.request = request
        _draft = State(initialValue: request.draft)
    }

    var body: some View {
        NavigationStack {
            Form {
                fields
                if request.block != nil { removal }
            }
            .formStyle(.grouped)
            .navigationTitle(request.block == nil ? "Set Time Aside" : "Time Block")
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button(request.block == nil ? "Add" : "Save") {
                        var request = request
                        request.draft = draft
                        run { try await agenda.save(request) }
                    }
                    .disabled(draft.problem != nil || isWorking)
                }
            }
        }
        #if os(macOS)
        .frame(width: 420, height: request.block == nil ? 400 : 480)
        #endif
    }

    @ViewBuilder
    private var fields: some View {
        Section {
            if let task {
                LabeledContent("Task", value: task.title)
            }
            TextField("Title", text: $draft.title, prompt: Text(task == nil ? "Focus" : "Same as the task"))
            DatePicker(draft.recurrence == nil ? "Day" : "First day", selection: Binding(
                get: { draft.date.startOfDay() },
                set: { move(to: DueDate($0)) }
            ), displayedComponents: .date)
            DatePicker("Starts", selection: Binding(
                get: { draft.date.at(draft.start) },
                set: { draft.start = DueTime($0) }
            ), displayedComponents: .hourAndMinute)
            Picker("Length", selection: $draft.minutes) {
                ForEach(Set(Self.lengths + [draft.minutes]).sorted(), id: \.self) { Text(Self.length($0)).tag($0) }
            }
            Picker("Repeat", selection: $draft.recurrence) {
                Text("Never").tag(String?.none)
                let presets = RepeatOption.presets(for: draft.date)
                ForEach(presets) { Text($0.title).tag(Optional($0.rule)) }
                if let rule = draft.recurrence, !presets.contains(where: { $0.rule == rule }) {
                    Text(rule.prefix(1).uppercased() + rule.dropFirst()).tag(Optional(rule))
                }
            }
        } footer: {
            Group {
                if let problem = error ?? (draft.title.isEmpty && task == nil ? nil : draft.problem) {
                    Text(problem).foregroundStyle(.red)
                } else if request.block?.draft.recurrence != nil {
                    Text("Changes apply to every day it repeats.")
                } else if task != nil, draft.recurrence != nil {
                    Text("It stops repeating when the task is done.")
                }
            }
            .leadingFooter()
        }
        Section {
            Picker("Bookings", selection: $draft.isProtected) {
                if task != nil { Text("Follow the task's priority").tag(Bool?.none) }
                Text("Protected").tag(Optional(true))
                // A block on its own has no priority to follow, so not set means open.
                Text("Open").tag(task == nil && draft.isProtected == nil ? Bool?.none : Optional(false))
            }
        } footer: {
            Text(isProtected
                ? "Shows you as busy in Google Calendar, so nobody can book over it."
                : "Shows you as free in Google Calendar, so people can still book this time.")
                .leadingFooter()
        }
    }

    private var removal: some View {
        Section {
            if let occurrence = request.occurrence, occurrence.repeats {
                Button("Skip \(occurrence.date.label())") { run { try await agenda.skip(occurrence) } }
            }
            Button(request.block?.draft.recurrence == nil ? "Delete Block" : "Delete Every Day", role: .destructive) {
                if let block = request.block { run { try await agenda.delete(block.id) } }
            }
        }
        .disabled(isWorking)
    }

    private var task: TaskItem? { draft.taskID.flatMap(store.task) }

    /// What the server will make of it: High-priority tasks' blocks are protected.
    private var isProtected: Bool { draft.isProtected ?? ((task?.priority ?? 0) == 3) }

    /// Changes the day. A rule that named the old day ("every week on thu")
    /// names the new one instead.
    private func move(to day: DueDate) {
        if let index = RepeatOption.presets(for: draft.date).firstIndex(where: { $0.rule == draft.recurrence }) {
            draft.recurrence = RepeatOption.presets(for: day)[index].rule
        }
        draft.date = day
    }

    private func run(_ action: @escaping () async throws -> Void) {
        isWorking = true
        Task {
            defer { isWorking = false }
            do {
                try await action()
                dismiss()
            } catch {
                self.error = error.localizedDescription
            }
        }
    }

    /// "45 min", "1 hr, 30 min"
    private static func length(_ minutes: Int) -> String {
        Duration.seconds(minutes * 60).formatted(.units(allowed: [.hours, .minutes], width: .abbreviated))
    }
}
