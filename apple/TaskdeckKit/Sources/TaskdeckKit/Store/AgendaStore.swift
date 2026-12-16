import Foundation
import Observation

/// Time blocks and Google Calendar events for the coming weeks.
///
/// The server works out repeating blocks and reads Google, so unlike tasks
/// these aren't kept in the local copy: they're fetched, and the last answer
/// stays up while offline.
@MainActor
@Observable
public final class AgendaStore {
    /// How many days are fetched, from today: eight weeks.
    public static let days = 56

    /// The last answer, once there is one.
    public private(set) var agenda: Agenda?
    /// The days ``agenda`` covers.
    public private(set) var covered: ClosedRange<DueDate>?
    /// A run of days outside ``covered`` that the calendar is showing, and
    /// its agenda.
    public private(set) var window: (days: ClosedRange<DueDate>, agenda: Agenda?)?
    /// Why the agenda couldn't be fetched, if the server answered at all.
    public private(set) var error: String?
    /// The block being made or changed, for the editor.
    public var editing: BlockRequest?

    private let remote: any AgendaRemote
    /// Counts fetches, so a slow old answer can't replace a newer one.
    private var latest = 0

    public init(remote: any AgendaRemote) {
        self.remote = remote
    }

    /// Fetches the agenda from today on.
    public func load(now: Date = .now) async {
        latest += 1
        let fetch = latest
        let today = DueDate(now)
        let days = today...today.adding(days: Self.days - 1)
        do {
            let answer = try await remote.agenda(from: days.lowerBound, to: days.upperBound)
            var outside: Agenda?
            if let window, !(days.contains(window.days.lowerBound) && days.contains(window.days.upperBound)) {
                outside = try await remote.agenda(from: window.days.lowerBound, to: window.days.upperBound)
            }
            guard fetch == latest else { return }
            if agenda != answer { agenda = answer }
            covered = days
            if let current = window, let outside { window = (current.days, outside) }
            error = nil
        } catch {
            guard fetch == latest else { return }
            // Being offline already shows in the status line.
            self.error = (error as? RemoteError)?.errorDescription
        }
    }

    /// The agenda for `days`, as far as it's known: the main one when it
    /// covers them, else the calendar's window.
    public func agenda(for days: ClosedRange<DueDate>) -> Agenda? {
        if let covered, covered.contains(days.lowerBound), covered.contains(days.upperBound) { return agenda }
        if let window, window.days == days { return window.agenda }
        return agenda
    }

    /// Shows `days` in the calendar, fetching them if the main agenda
    /// doesn't cover them.
    public func show(_ days: ClosedRange<DueDate>) async {
        if let covered, covered.contains(days.lowerBound), covered.contains(days.upperBound) { return }
        if window?.days == days, window?.agenda != nil { return }
        window = (days, window?.days == days ? window?.agenda : nil)
        do {
            let answer = try await remote.agenda(from: days.lowerBound, to: days.upperBound)
            if window?.days == days { window = (days, answer) }
        } catch {
            self.error = (error as? RemoteError)?.errorDescription
        }
    }

    /// The days of a task's blocks from today on, soonest first.
    public func blocks(for taskID: String) -> [BlockOccurrence] {
        agenda?.blocks.filter { $0.taskID == taskID } ?? []
    }

    /// A new block on `day` (or today), an hour long in the first free gap.
    public func newBlock(on day: DueDate? = nil, for task: TaskItem? = nil, now: Date = .now) {
        let today = DueDate(now)
        let day = max(day ?? today, today)
        let start = (agenda ?? Agenda()).freeStart(on: day, minutes: 60, earliest: day == today ? DueTime(now) : nil)
        editing = BlockRequest(block: nil, occurrence: nil, draft: BlockDraft(taskID: task?.id, date: day, start: start))
    }

    /// Opens a block in the editor, with the day it was opened from.
    public func edit(_ occurrence: BlockOccurrence) async throws {
        let block = try await remote.block(id: occurrence.blockID)
        editing = BlockRequest(block: block, occurrence: occurrence, draft: block.draft)
    }

    /// Creates or changes a block, then fetches the agenda again.
    public func save(_ request: BlockRequest) async throws {
        var draft = request.draft
        draft.title = draft.title.trimmingCharacters(in: .whitespacesAndNewlines)
        if let block = request.block {
            try await remote.updateBlock(block, to: draft)
        } else {
            try await remote.createBlock(draft)
        }
        await load()
    }

    /// Deletes a block, every day of it if it repeats.
    public func delete(_ blockID: String) async throws {
        try await remote.deleteBlock(id: blockID)
        await load()
    }

    /// Moves one day of a block to another day or time, or changes its
    /// length. One day of a repeating block becomes a block of its own, and
    /// the series skips that day.
    public func move(_ occurrence: BlockOccurrence, to day: DueDate, start: DueTime, minutes: Int) async throws {
        let minutes = max(5, min(minutes, DueTime.minutesPerDay - start.minuteOfDay))
        var moved = occurrence
        moved.date = day
        moved.start = start
        moved.minutes = minutes
        guard moved != occurrence else { return }
        update { blocks in
            if let index = blocks.firstIndex(of: occurrence) { blocks[index] = moved }
        }
        do {
            let block = try await remote.block(id: occurrence.blockID)
            var draft = block.draft
            draft.date = day
            draft.start = start
            draft.minutes = minutes
            if occurrence.repeats {
                draft.recurrence = nil
                try await remote.skipBlock(id: occurrence.blockID, on: occurrence.date)
                try await remote.createBlock(draft)
            } else {
                try await remote.updateBlock(block, to: draft)
            }
        } catch {
            await load()
            throw error
        }
        await load()
    }

    /// Sets time aside for a task: at `start` on `day`, or in the first free
    /// gap that day, for `minutes`.
    public func schedule(_ task: TaskItem, on day: DueDate, at start: DueTime? = nil, minutes: Int = 60, now: Date = .now) async throws {
        let today = DueDate(now)
        let start = start ?? (agenda(for: day...day) ?? Agenda()).freeStart(on: day, minutes: minutes, earliest: day == today ? DueTime(now) : nil)
        let minutes = max(5, min(minutes, DueTime.minutesPerDay - start.minuteOfDay))
        let placeholder = BlockOccurrence(blockID: "new-\(UUID().uuidString)", date: day, start: start, minutes: minutes, title: task.title, taskID: task.id)
        update { $0.append(placeholder) }
        do {
            try await remote.createBlock(BlockDraft(taskID: task.id, date: day, start: start, minutes: minutes))
        } catch {
            await load()
            throw error
        }
        await load()
    }

    /// Changes the blocks shown at once, before the server answers.
    private func update(_ change: (inout [BlockOccurrence]) -> Void) {
        if var current = agenda {
            change(&current.blocks)
            agenda = current
        }
        if let current = window, var shown = current.agenda {
            change(&shown.blocks)
            window = (current.days, shown)
        }
    }

    /// Drops one day of a repeating block.
    public func skip(_ occurrence: BlockOccurrence) async throws {
        try await remote.skipBlock(id: occurrence.blockID, on: occurrence.date)
        await load()
    }
}

/// A block open in the editor.
public struct BlockRequest: Identifiable, Hashable, Sendable {
    public let id = UUID()
    /// The block as the server has it; `nil` for a new one.
    public let block: TimeBlock?
    /// The day it was opened from, for an existing block.
    public let occurrence: BlockOccurrence?
    public var draft: BlockDraft

    public init(block: TimeBlock?, occurrence: BlockOccurrence?, draft: BlockDraft) {
        self.block = block
        self.occurrence = occurrence
        self.draft = draft
    }
}
