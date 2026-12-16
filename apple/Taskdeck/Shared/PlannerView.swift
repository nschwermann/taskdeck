import SwiftUI
import TaskdeckKit

/// Who plans the day.
enum PlannerEngine: String, CaseIterable, Identifiable {
    /// The server, with its own Claude API key.
    case server
    /// Claude Code on this Mac, which can read the person's notes.
    case local

    var id: String { rawValue }

    var title: String {
        switch self {
        case .server: "Taskdeck server"
        case .local: "Claude Code on this Mac"
        }
    }
}

/// Settings for planning, kept in the app's defaults.
enum PlannerSettings {
    static let engineKey = "planner.engine"
    static let claudePathKey = "planner.claudePath"
    static let notesFolderKey = "planner.notesFolder"
    static let modelKey = "planner.model"

    static var defaultEngine: PlannerEngine {
        #if os(macOS)
        ClaudeCodePlanner.findExecutable() != nil ? .local : .server
        #else
        .server
        #endif
    }
}

/// Plans a day with AI: asks for a plan, lays it out on the day to rework by
/// hand, and on Apply sets the time aside and moves what didn't fit. Nothing
/// changes until then.
struct PlannerView: View {
    @Environment(TaskdeckStore.self) private var store
    @Environment(AgendaStore.self) private var agenda
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let day: DueDate

    @AppStorage(PlannerSettings.engineKey) private var engine = PlannerSettings.defaultEngine
    @AppStorage(PlannerSettings.claudePathKey) private var claudePath = ""
    @AppStorage(PlannerSettings.notesFolderKey) private var notesFolder = ""
    @AppStorage(PlannerSettings.modelKey) private var claudeModel = ""
    @State private var guidance = ""
    @State private var state = Phase.asking
    @State private var running: Task<Void, Never>?
    @State private var draft: PlanDraft?
    /// The tasks the plan first placed or moved, kept in view if taken off.
    @State private var proposed: Set<String> = []
    @State private var applying = false

    private enum Phase {
        case asking
        case planning
        case planned
        case failed(String)
    }

    var body: some View {
        VStack(spacing: 0) {
            header
            Rectangle().fill(Theme.hairline).frame(height: 1)
            if case .planned = state, let draft {
                PlanBoard(draft: Binding(get: { self.draft ?? draft }, set: { self.draft = $0 }), fixed: fixedItems, earliest: earliest, unplanned: unplanned(draft))
            } else {
                ScrollView {
                    VStack(alignment: .leading, spacing: 16) {
                        switch state {
                        case .asking, .planned: ask
                        case .planning: progress
                        case .failed(let message):
                            ask
                            Label(message, systemImage: "exclamationmark.triangle.fill")
                                .foregroundStyle(.orange)
                                .textSelection(.enabled)
                        }
                    }
                    .padding(22)
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
            }
            Rectangle().fill(Theme.hairline).frame(height: 1)
            footer
        }
        .frame(width: isPlanned ? 960 : 620, height: isPlanned ? 740 : 560)
        .background(Theme.canvas)
        .onDisappear { running?.cancel() }
    }

    // MARK: Parts

    private var header: some View {
        HStack(spacing: 12) {
            Image(systemName: "sparkles")
                .font(.system(size: 17, weight: .semibold))
                .foregroundStyle(.white)
                .frame(width: 34, height: 34)
                .background(LinearGradient(colors: [.accentColor, .purple], startPoint: .topLeading, endPoint: .bottomTrailing), in: RoundedRectangle(cornerRadius: 9, style: .continuous))
            VStack(alignment: .leading, spacing: 1) {
                Text("Plan \(dayName)").font(.system(size: 17, weight: .bold))
                Text(day.startOfDay().formatted(.dateTime.weekday(.wide).month(.wide).day()))
                    .font(.callout)
                    .foregroundStyle(.secondary)
            }
            Spacer()
            Picker("Planner", selection: $engine) {
                ForEach(PlannerEngine.allCases) { Text($0.title).tag($0) }
            }
            .labelsHidden()
            .fixedSize()
            .disabled(isPlanning)
        }
        .padding(.horizontal, 20)
        .padding(.vertical, 14)
    }

    private var ask: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Anything to keep in mind?").font(Theme.sectionTitle)
            TextField("Gym at 5, deep work in the morning, keep the afternoon light…", text: $guidance, axis: .vertical)
                .textFieldStyle(.plain)
                .lineLimit(3...6)
                .padding(10)
                .card(cornerRadius: 10)
            Text(engineNote)
                .font(.caption)
                .foregroundStyle(.secondary)
        }
    }

    private var engineNote: String {
        switch engine {
        case .server:
            "The server plans around your meetings with its own API key. It sees your tasks and calendar, not your notes."
        case .local:
            notesFolder.isEmpty
                ? "Claude Code on this Mac plans with your own sign-in. Pick a notes folder in Settings › Planning to let it read your notes too."
                : "Claude Code on this Mac plans with your own sign-in, after reading what's relevant in \(URL(filePath: notesFolder).lastPathComponent). It can read, never change, your notes."
        }
    }

    private var progress: some View {
        VStack(spacing: 14) {
            ProgressView().controlSize(.large)
            Text(engine == .local && !notesFolder.isEmpty ? "Reading your notes and laying out the day…" : "Laying out the day…")
                .foregroundStyle(.secondary)
            Text("This can take a minute.").font(.caption).foregroundStyle(.tertiary)
        }
        .frame(maxWidth: .infinity)
        .padding(.top, 120)
    }

    /// What's already on the day: meetings, and blocks set aside before.
    private var fixedItems: [PlanFixed] {
        let shown = agenda.agenda(for: day...day)
        let events = (shown?.events ?? []).filter { !$0.isAllDay }.compactMap { event in
            event.minutes(on: day).map { PlanFixed(id: "event/\(event.id)", range: $0, title: event.title, isBusy: event.isBusy) }
        }
        let blocks = (shown?.blocks ?? []).filter { $0.date == day }.map { block in
            PlanFixed(id: "block/\(block.id)", range: block.range, title: block.title, isBusy: true)
        }
        return events + blocks
    }

    /// Nothing is planned before now on today.
    private var earliest: Int {
        day == DueDate(.now) ? DueTime(.now).minuteOfDay : 0
    }

    /// Tasks due by the day, or first in the plan, that have no time on it.
    private func unplanned(_ draft: PlanDraft) -> [TaskItem] {
        let snapshot = store.snapshot
        let blocked = Set((agenda.agenda(for: day...day)?.blocks ?? []).filter { $0.date == day }.compactMap(\.taskID))
        let due = snapshot.scheduledTasks.filter { $0.dueDate.map { $0 <= day } ?? false }.map(\.id)
        let ids = Set(due).union(proposed).subtracting(draft.taskIDs).subtracting(blocked)
        let tasks = ids.compactMap { snapshot.tasks[$0] }.filter { !$0.isDone && $0.parentID == nil && !snapshot.isTemplated($0) }
        return Array(tasks.sorted { a, b in
            if a.dueDate != b.dueDate {
                guard let first = a.dueDate else { return false }
                guard let second = b.dueDate else { return true }
                return first < second
            }
            if a.priority != b.priority { return a.priority > b.priority }
            return a.title.localizedStandardCompare(b.title) == .orderedAscending
        }.prefix(30))
    }

    private var clashCount: Int {
        draft?.clashes(with: fixedItems.filter(\.isBusy).map { ($0.range, $0.title) }).count ?? 0
    }

    private var footer: some View {
        HStack {
            Button("Cancel") { dismiss() }
                .keyboardShortcut(.cancelAction)
            Spacer()
            switch state {
            case .asking, .failed:
                Button { plan() } label: { Label("Plan the Day", systemImage: "sparkles") }
                    .buttonStyle(PillButtonStyle(prominent: true))
                    .keyboardShortcut(.defaultAction)
            case .planning:
                Button("Stop") {
                    running?.cancel()
                    state = .asking
                }
            case .planned:
                Button("Start Over") { state = .asking }
                if clashCount > 0 {
                    Label(clashCount == 1 ? "1 block overlaps" : "\(clashCount) blocks overlap", systemImage: "exclamationmark.triangle.fill")
                        .font(.callout)
                        .foregroundStyle(.orange)
                        .padding(.leading, 8)
                }
                let count = draft?.chosenCount ?? 0
                Button(action: apply) {
                    if applying { ProgressView().controlSize(.small) } else { Text(count == 0 ? "Apply" : "Apply \(count) Changes") }
                }
                .buttonStyle(PillButtonStyle(prominent: true))
                .keyboardShortcut(.defaultAction)
                .disabled(count == 0 || applying)
            }
        }
        .padding(.horizontal, 20)
        .padding(.vertical, 12)
    }

    // MARK: Doing it

    private var isPlanning: Bool {
        if case .planning = state { true } else { false }
    }

    private var dayName: String {
        let label = day.label()
        return ["Today", "Tomorrow"].contains(label) ? label.lowercased() : label
    }

    private var isPlanned: Bool {
        if case .planned = state { draft != nil } else { false }
    }

    private func plan() {
        state = .planning
        let snapshot = store.snapshot
        let shown = agenda.agenda(for: day...day)
        let brief = PlanBrief(day: day, snapshot: snapshot, agenda: shown, guidance: guidance)
        let engine = engine
        let guidance = guidance
        running = Task {
            do {
                let raw: PlanProposal
                switch engine {
                case .server:
                    guard let planner = model.planner else { throw PlanError.noServer }
                    raw = try await planner.planDay(day, guidance: guidance)
                case .local:
                    #if os(macOS)
                    let path = claudePath.isEmpty ? ClaudeCodePlanner.findExecutable()?.path ?? "" : claudePath
                    let folder = notesFolder.isEmpty ? nil : URL(filePath: notesFolder, directoryHint: .isDirectory)
                    let planner = ClaudeCodePlanner(executable: URL(filePath: path), notesFolder: folder, model: claudeModel.isEmpty ? nil : claudeModel)
                    raw = try await planner.plan(brief)
                    #else
                    throw PlanError.noServer
                    #endif
                }
                try Task.checkCancellation()
                let plan = raw.validated(for: day, snapshot: store.snapshot, agenda: agenda.agenda(for: day...day))
                proposed = Set(plan.blocks.compactMap(\.taskID)).union(plan.deferrals.map(\.taskID))
                draft = PlanDraft(plan, day: day)
                state = .planned
            } catch is CancellationError {
                return
            } catch {
                state = .failed(error.localizedDescription)
            }
        }
    }

    private enum PlanError: LocalizedError {
        case noServer
        var errorDescription: String? { "Sign in to a Taskdeck server to plan with it, or pick Claude Code on this Mac." }
    }

    private func apply() {
        guard let chosen = draft?.chosen else { return }
        applying = true
        Task {
            for block in chosen.blocks {
                do {
                    if let id = block.taskID, var task = store.task(id) {
                        if task.dueDate.map({ $0 < day }) ?? true {
                            task.dueDate = day
                            await store.save(task)
                        }
                        try await agenda.schedule(task, on: day, at: block.startTime, minutes: block.minutes)
                    } else if let title = block.title {
                        try await agenda.save(BlockRequest(block: nil, occurrence: nil, draft: BlockDraft(title: title, date: day, start: block.startTime, minutes: block.minutes)))
                    }
                } catch {
                    store.banner = error.localizedDescription
                }
            }
            for move in chosen.moves {
                guard var task = store.task(move.taskID) else { continue }
                task.dueDate = move.toDate
                if move.toDate == nil { task.dueTime = nil }
                await store.save(task)
            }
            applying = false
            dismiss()
        }
    }
}
