import Foundation
import Testing
@testable import TaskdeckKit

@Suite struct PlanDraftTests {
    private let today = day("2026-12-16")

    /// a 09:00–10:00, lunch 12:00–12:45, b 14:00–14:30; c moves to the 18th.
    private func draft() -> PlanDraft {
        PlanDraft(PlanProposal(summary: "Day", blocks: [
            .init(taskID: "a", start: DueTime("09:00")!, minutes: 60),
            .init(title: "Lunch", start: DueTime("12:00")!, minutes: 45),
            .init(taskID: "b", start: DueTime("14:00")!, minutes: 30),
        ], deferrals: [.init(taskID: "c", toDate: day("2026-12-18"))]), day: today)
    }

    private func id(_ draft: PlanDraft, _ key: String) -> Int {
        draft.blocks.first { $0.taskID == key || $0.title == key }!.id
    }

    @Test func movesAndStretchesWithinTheDay() {
        var plan = draft()
        let a = id(plan, "a")
        plan.move(a, to: 23 * 60 + 30)
        #expect(plan.block(a)?.range == (23 * 60)..<(24 * 60))
        plan.move(a, to: -30)
        #expect(plan.block(a)?.start == 0)
        plan.resize(a, to: 5)
        #expect(plan.block(a)?.minutes == PlanDraft.shortest)
        plan.move(a, to: 23 * 60)
        plan.resize(a, to: 120)
        #expect(plan.block(a)?.minutes == 60)
    }

    @Test func swapsKeepTheStretchTheyCover() {
        var plan = draft()
        // a (60 min at 09:00) and b (30 min at 14:00), four hours apart.
        plan.swap(id(plan, "b"), id(plan, "a"))
        #expect(plan.block(id(plan, "b"))?.start == 9 * 60)
        #expect(plan.block(id(plan, "a"))?.range == (13 * 60 + 30)..<(14 * 60 + 30))

        // Back-to-back blocks stay back to back.
        var tight = PlanDraft(PlanProposal(summary: "", blocks: [
            .init(taskID: "x", start: DueTime("10:00")!, minutes: 30),
            .init(taskID: "y", start: DueTime("10:30")!, minutes: 90),
        ]), day: today)
        tight.swap(id(tight, "x"), id(tight, "y"))
        #expect(tight.block(id(tight, "y"))?.range == 600..<690)
        #expect(tight.block(id(tight, "x"))?.range == 690..<720)
    }

    @Test func blocksLeaveTheDayAndComeBack() {
        var plan = draft()
        plan.unplan(id(plan, "a"), movingTo: today.adding(days: 1))
        #expect(plan.blocks.map(\.title) == ["Lunch", nil])
        #expect(plan.moves.map(\.taskID) == ["c", "a"])
        #expect(plan.moves.last?.toDate == today.adding(days: 1))

        // A free-standing block has nowhere to move to; it just goes.
        plan.unplan(id(plan, "Lunch"), movingTo: nil)
        #expect(plan.blocks.count == 1)

        // Placing a moved task takes it out of the moves.
        let placed = plan.place(task: "c", at: 10 * 60, minutes: 30)
        #expect(plan.block(placed)?.range == 600..<630)
        #expect(plan.moves.map(\.taskID) == ["a"])

        // Placing a task already on the day moves its block.
        let again = plan.place(task: "b", at: 16 * 60, minutes: 99)
        #expect(again == id(plan, "b"))
        #expect(plan.block(again)?.range == 960..<990)

        // To the backlog, with no date.
        plan.moveTask("b", to: nil)
        #expect(plan.blocks.map(\.taskID) == ["c"])
        #expect(plan.moves.first { $0.taskID == "b" }?.toDate == nil)
        plan.keep("b")
        #expect(plan.taskIDs == ["a", "c"])
    }

    @Test func findsClashesAndFreeTime() {
        var plan = draft()
        let standup = (range: (9 * 60 + 30)..<(10 * 60), title: "Standup")
        #expect(plan.clashes(with: [standup]) == [id(plan, "a"): "Standup"])

        // An unticked block clashes with nothing.
        plan.setIncluded(block: id(plan, "a"), false)
        #expect(plan.clashes(with: [standup]).isEmpty)
        #expect(plan.chosenCount == 3)

        plan.move(id(plan, "b"), to: 12 * 60 + 30)
        #expect(plan.clashes(with: []) == [id(plan, "b"): "Lunch", id(plan, "Lunch"): "another block"])

        // Free time skips meetings and ticked blocks, on the grid.
        let fixed = [(9 * 60)..<(9 * 60 + 50)]
        #expect(plan.firstFreeStart(minutes: 30, earliest: 9 * 60 + 5, fixed: fixed) == 10 * 60)
        #expect(plan.firstFreeStart(minutes: 60, earliest: 11 * 60 + 30, fixed: fixed) == 13 * 60)
        #expect(plan.firstFreeStart(minutes: 30, earliest: 23 * 60 + 50, fixed: []) == nil)
    }
}
