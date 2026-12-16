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

/// Plans a day with AI: asks for a plan, shows it, and on Apply sets the
/// time aside and moves what didn't fit. Nothing changes until then.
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
    @State private var skippedBlocks: Set<String> = []
    @State private var skippedMoves: Set<String> = []
    @State private var applying = false

    private enum Phase {
        case asking
        case planning
        case planned(PlanProposal)
        case failed(String)
    }

    var body: some View {
        VStack(spacing: 0) {
            header
            Rectangle().fill(Theme.hairline).frame(height: 1)
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    switch state {
                    case .asking: ask
                    case .planning: progress
                    case .planned(let plan): proposal(plan)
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
            Rectangle().fill(Theme.hairline).frame(height: 1)
            footer
        }
        .frame(width: 620, height: 640)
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

    private func proposal(_ plan: PlanProposal) -> some View {
        VStack(alignment: .leading, spacing: 16) {
            if !plan.summary.isEmpty {
                HStack(alignment: .top, spacing: 10) {
                    Image(systemName: "sparkles").foregroundStyle(.tint)
                    Text(plan.summary).textSelection(.enabled)
                }
                .padding(12)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(Color.accentColor.opacity(0.1), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
            }
            if plan.blocks.isEmpty && plan.deferrals.isEmpty {
                Text("Nothing to change: the day is full, or there's nothing to fit in.")
                    .foregroundStyle(.secondary)
            }
            if !plan.blocks.isEmpty {
                Text("Time blocks").font(Theme.sectionTitle)
                VStack(spacing: 6) {
                    ForEach(mergedTimeline(plan)) { entry in
                        switch entry {
                        case .fixed(let time, let title): fixedRow(time: time, title: title)
                        case .proposed(let block): blockRow(block)
                        }
                    }
                }
            }
            if !plan.deferrals.isEmpty {
                Text("Move to another day").font(Theme.sectionTitle).padding(.top, 4)
                VStack(spacing: 6) {
                    ForEach(plan.deferrals) { moveRow($0) }
                }
            }
        }
    }

    private enum Entry: Identifiable {
        case fixed(String, String)
        case proposed(PlanProposal.Block)

        var id: String {
            switch self {
            case .fixed(let time, let title): "fixed/\(time)/\(title)"
            case .proposed(let block): "block/\(block.id)"
            }
        }

        var minute: Int {
            switch self {
            case .fixed(let time, _): DueTime(String(time.prefix(5)))?.minuteOfDay ?? 0
            case .proposed(let block): block.start.minuteOfDay
            }
        }
    }

    /// The proposed blocks among the meetings and blocks already on the day.
    private func mergedTimeline(_ plan: PlanProposal) -> [Entry] {
        let shown = agenda.agenda(for: day...day)
        let events: [Entry] = (shown?.events ?? []).filter { $0.isBusy && !$0.isAllDay && $0.minutes(on: day) != nil }.compactMap { event in
            guard let start = event.startTime, let end = event.endTime else { return nil }
            return .fixed("\(start)–\(end)", event.title)
        }
        let blocks: [Entry] = (shown?.blocks ?? []).filter { $0.date == day }.map { block in
            .fixed("\(block.start)–\(DueTime(minuteOfDay: block.range.upperBound).map(\.description) ?? "24:00")", block.title)
        }
        return (events + blocks + plan.blocks.map(Entry.proposed)).sorted { $0.minute < $1.minute }
    }

    private func fixedRow(time: String, title: String) -> some View {
        HStack(spacing: 10) {
            Image(systemName: "lock.fill").font(.caption).foregroundStyle(.tertiary).frame(width: 18)
            Text(time).font(.system(size: 12).monospacedDigit()).foregroundStyle(.secondary).frame(width: 92, alignment: .leading)
            Text(title).foregroundStyle(.secondary).lineLimit(1)
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 6)
    }

    private func blockRow(_ block: PlanProposal.Block) -> some View {
        let on = !skippedBlocks.contains(block.id)
        let task = block.taskID.flatMap(store.task)
        return HStack(alignment: .top, spacing: 10) {
            Toggle("Include", isOn: Binding(get: { on }, set: { if $0 { skippedBlocks.remove(block.id) } else { skippedBlocks.insert(block.id) } }))
                .toggleStyle(.checkbox)
                .labelsHidden()
                .frame(width: 18)
            Text("\(block.start)–\(block.end?.description ?? "24:00")")
                .font(.system(size: 12, weight: .semibold).monospacedDigit())
                .foregroundStyle(.tint)
                .frame(width: 92, alignment: .leading)
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 6) {
                    Text(task?.title ?? block.title ?? "Block").font(.system(size: 13, weight: .medium))
                    if task == nil {
                        Text("new block").font(.caption2.weight(.semibold)).foregroundStyle(.secondary)
                            .padding(.horizontal, 5).padding(.vertical, 1)
                            .background(Theme.raised, in: Capsule())
                    }
                }
                if let reason = block.reason, !reason.isEmpty {
                    Text(reason).font(.caption).foregroundStyle(.secondary)
                }
            }
            Spacer(minLength: 0)
        }
        .padding(10)
        .card(cornerRadius: 10, fill: on ? Theme.surface : .clear)
        .opacity(on ? 1 : 0.55)
    }

    private func moveRow(_ move: PlanProposal.Deferral) -> some View {
        let on = !skippedMoves.contains(move.id)
        return HStack(alignment: .top, spacing: 10) {
            Toggle("Include", isOn: Binding(get: { on }, set: { if $0 { skippedMoves.remove(move.id) } else { skippedMoves.insert(move.id) } }))
                .toggleStyle(.checkbox)
                .labelsHidden()
                .frame(width: 18)
            Image(systemName: "arrow.turn.down.right").foregroundStyle(.secondary).frame(width: 18)
            VStack(alignment: .leading, spacing: 2) {
                Text(store.task(move.taskID)?.title ?? "Task").font(.system(size: 13, weight: .medium))
                Text("To \(move.toDate.label())" + (move.reason.map { " · \($0)" } ?? ""))
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            Spacer(minLength: 0)
        }
        .padding(10)
        .card(cornerRadius: 10, fill: on ? Theme.surface : .clear)
        .opacity(on ? 1 : 0.55)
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
            case .planned(let plan):
                Button("Start Over") { state = .asking }
                let count = chosenCount(plan)
                Button { apply(plan) } label: {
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

    private func chosenCount(_ plan: PlanProposal) -> Int {
        plan.blocks.count { !skippedBlocks.contains($0.id) } + plan.deferrals.count { !skippedMoves.contains($0.id) }
    }

    private func plan() {
        state = .planning
        skippedBlocks = []
        skippedMoves = []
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
                state = .planned(raw.validated(for: day, snapshot: store.snapshot, agenda: agenda.agenda(for: day...day)))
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

    private func apply(_ plan: PlanProposal) {
        applying = true
        Task {
            for block in plan.blocks where !skippedBlocks.contains(block.id) {
                do {
                    if let id = block.taskID, var task = store.task(id) {
                        if task.dueDate.map({ $0 < day }) ?? true {
                            task.dueDate = day
                            await store.save(task)
                        }
                        try await agenda.schedule(task, on: day, at: block.start, minutes: block.minutes)
                    } else if let title = block.title {
                        try await agenda.save(BlockRequest(block: nil, occurrence: nil, draft: BlockDraft(title: title, date: day, start: block.start, minutes: block.minutes)))
                    }
                } catch {
                    store.banner = error.localizedDescription
                }
            }
            for move in plan.deferrals where !skippedMoves.contains(move.id) {
                guard var task = store.task(move.taskID) else { continue }
                task.dueDate = move.toDate
                await store.save(task)
            }
            applying = false
            dismiss()
        }
    }
}
