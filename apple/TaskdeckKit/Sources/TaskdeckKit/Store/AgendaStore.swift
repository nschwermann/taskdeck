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
        do {
            let answer = try await remote.agenda(from: today, to: today.adding(days: Self.days - 1))
            guard fetch == latest else { return }
            if agenda != answer { agenda = answer }
            error = nil
        } catch {
            guard fetch == latest else { return }
            // Being offline already shows in the status line.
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
