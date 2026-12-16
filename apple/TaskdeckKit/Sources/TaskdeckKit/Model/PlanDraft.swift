import Foundation

/// A proposed plan the person is reworking before applying it: blocks move,
/// stretch, swap places, leave the day or come back, and moves change days.
/// Nothing reaches the server until it's applied.
public struct PlanDraft: Hashable, Sendable {
    public let day: DueDate
    public var summary: String
    public private(set) var blocks: [Block]
    public private(set) var moves: [Move]
    private var nextID = 0

    /// Times snap to this many minutes when a block is dragged or stretched.
    public static let snap = 15
    /// The shortest block a drag can make.
    public static let shortest = 15

    public struct Block: Identifiable, Hashable, Sendable {
        public let id: Int
        /// The task it's for, or `nil` for a block with a title of its own.
        public var taskID: String?
        public var title: String?
        /// Minutes after midnight.
        public var start: Int
        public var minutes: Int
        public var reason: String?
        /// Whether Apply sets this block; unticked ones stay in view.
        public var included = true

        public var range: Range<Int> { start..<(start + minutes) }
        public var startTime: DueTime { DueTime(minuteOfDay: start) ?? DueTime(hour: 0, minute: 0)! }
        public var endTime: DueTime? { DueTime(minuteOfDay: start + minutes) }
    }

    /// A task leaving the day: to a later one, or to the backlog with no date.
    public struct Move: Identifiable, Hashable, Sendable {
        public var id: String { taskID }
        public let taskID: String
        /// The new due date, or `nil` for no date.
        public var toDate: DueDate?
        public var reason: String?
        public var included = true
    }

    public init(_ plan: PlanProposal, day: DueDate) {
        self.day = day
        summary = plan.summary
        blocks = []
        moves = plan.deferrals.map { Move(taskID: $0.taskID, toDate: $0.toDate, reason: $0.reason) }
        for block in plan.blocks {
            append(taskID: block.taskID, title: block.title, start: block.start.minuteOfDay, minutes: block.minutes, reason: block.reason)
        }
    }

    // MARK: Reading

    public func block(_ id: Int) -> Block? { blocks.first { $0.id == id } }

    /// The tasks the draft places or moves.
    public var taskIDs: Set<String> {
        Set(blocks.compactMap(\.taskID)).union(moves.map(\.taskID))
    }

    /// How many changes Apply would make.
    public var chosenCount: Int {
        blocks.count(where: \.included) + moves.count(where: \.included)
    }

    /// The ticked blocks that overlap `fixed` time (busy meetings, blocks
    /// already on the day) or each other, with what they overlap.
    public func clashes(with fixed: [(range: Range<Int>, title: String)]) -> [Int: String] {
        var found: [Int: String] = [:]
        let ticked = blocks.filter(\.included)
        for block in ticked {
            if let hit = fixed.first(where: { $0.range.overlaps(block.range) }) {
                found[block.id] = hit.title
            } else if let other = ticked.first(where: { $0.id != block.id && $0.range.overlaps(block.range) }) {
                found[block.id] = other.title ?? "another block"
            }
        }
        return found
    }

    /// The first start at or after `earliest` where `minutes` fits around
    /// `fixed` time and the ticked blocks, on the snap grid, or `nil` if the
    /// day is full.
    public func firstFreeStart(minutes: Int, earliest: Int, fixed: [Range<Int>]) -> Int? {
        let taken = fixed + blocks.filter(\.included).map(\.range)
        var start = Self.snapped(earliest, rounding: .up)
        while start + minutes <= DueTime.minutesPerDay {
            let range = start..<(start + minutes)
            guard let hit = taken.filter({ $0.overlaps(range) }).max(by: { $0.upperBound < $1.upperBound }) else { return start }
            start = Self.snapped(hit.upperBound, rounding: .up)
        }
        return nil
    }

    /// The plan to apply: the ticked blocks and moves.
    public var chosen: (blocks: [Block], moves: [Move]) {
        (blocks.filter(\.included), moves.filter(\.included))
    }

    // MARK: Editing

    public mutating func setIncluded(block id: Int, _ included: Bool) {
        edit(id) { $0.included = included }
    }

    public mutating func setIncluded(move taskID: String, _ included: Bool) {
        guard let index = moves.firstIndex(where: { $0.taskID == taskID }) else { return }
        moves[index].included = included
    }

    /// Moves a block to start at `start`, kept within the day.
    public mutating func move(_ id: Int, to start: Int) {
        edit(id) { $0.start = Self.clamp(start, minutes: $0.minutes) }
    }

    /// Makes a block `minutes` long, at least the shortest and not past midnight.
    public mutating func resize(_ id: Int, to minutes: Int) {
        edit(id) { $0.minutes = min(max(minutes, Self.shortest), DueTime.minutesPerDay - $0.start) }
    }

    /// Trades two blocks' places. The earlier slot's start and the gap
    /// between them stay put, so the pair still covers the same stretch of
    /// the day when their lengths differ.
    public mutating func swap(_ a: Int, _ b: Int) {
        guard a != b, let first = blocks.first(where: { $0.id == a }), let second = blocks.first(where: { $0.id == b }) else { return }
        let (early, late) = first.start <= second.start ? (first, second) : (second, first)
        let gap = max(late.start - early.range.upperBound, 0)
        edit(late.id) { $0.start = Self.clamp(early.start, minutes: $0.minutes) }
        edit(early.id) { $0.start = Self.clamp(early.start + late.minutes + gap, minutes: $0.minutes) }
    }

    /// Takes a block off the day and out of the plan.
    public mutating func unplan(_ id: Int) {
        blocks.removeAll { $0.id == id }
    }

    /// Takes a task's block off the day and moves the task to `date` (`nil`
    /// for no date) instead. A free-standing block just leaves the plan.
    public mutating func unplan(_ id: Int, movingTo date: DueDate?) {
        guard let block = block(id) else { return }
        guard let taskID = block.taskID else { return unplan(id) }
        moveTask(taskID, to: date)
    }

    /// Puts a task on the day at `start`, ticked, taking it out of the moves.
    /// Returns the new block's id. A task already on the day is moved instead.
    @discardableResult
    public mutating func place(task taskID: String, at start: Int, minutes: Int) -> Int {
        moves.removeAll { $0.taskID == taskID }
        if let existing = blocks.first(where: { $0.taskID == taskID }) {
            move(existing.id, to: start)
            setIncluded(block: existing.id, true)
            return existing.id
        }
        return append(taskID: taskID, title: nil, start: start, minutes: minutes, reason: nil)
    }

    /// Puts a task in the moves, to `date` (`nil` for no date), and off the day.
    public mutating func moveTask(_ taskID: String, to date: DueDate?) {
        blocks.removeAll { $0.taskID == taskID }
        if let index = moves.firstIndex(where: { $0.taskID == taskID }) {
            moves[index].toDate = date
            moves[index].included = true
        } else {
            moves.append(Move(taskID: taskID, toDate: date, reason: nil))
        }
    }

    /// Takes a task out of the moves; it stays where it is.
    public mutating func keep(_ taskID: String) {
        moves.removeAll { $0.taskID == taskID }
    }

    // MARK: Helpers

    @discardableResult
    private mutating func append(taskID: String?, title: String?, start: Int, minutes: Int, reason: String?) -> Int {
        let length = min(max(minutes, 5), DueTime.minutesPerDay)
        let block = Block(id: nextID, taskID: taskID, title: title, start: Self.clamp(start, minutes: length), minutes: length, reason: reason)
        nextID += 1
        blocks.append(block)
        return block.id
    }

    private mutating func edit(_ id: Int, _ change: (inout Block) -> Void) {
        guard let index = blocks.firstIndex(where: { $0.id == id }) else { return }
        change(&blocks[index])
    }

    private static func clamp(_ start: Int, minutes: Int) -> Int {
        min(max(start, 0), DueTime.minutesPerDay - minutes)
    }

    /// `minute` on the snap grid.
    public static func snapped(_ minute: Int, rounding rule: FloatingPointRoundingRule = .toNearestOrAwayFromZero) -> Int {
        Int((Double(minute) / Double(snap)).rounded(rule)) * snap
    }
}
