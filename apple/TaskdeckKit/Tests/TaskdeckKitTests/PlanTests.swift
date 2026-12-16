import Foundation
import Testing
@testable import TaskdeckKit

@Suite struct PlanProposalTests {
    private let today = day("2026-12-16")
    private var midnight: Date { today.startOfDay() }

    private func tasks() -> Snapshot {
        var done = task("done", due: "2026-12-16")
        done.isDone = true
        var step = task("step")
        step.listID = "routine"
        return snapshot(
            [task("a", due: "2026-12-16"), task("b", due: "2026-12-14"), task("c"), done, step],
            lists: [TaskList(id: "inbox", name: "Inbox", position: 0), TaskList(id: "routine", name: "Morning", position: 1, isTemplate: true)]
        )
    }

    @Test func readsTheSharedJSONShape() throws {
        let json = """
        {"summary": "Busy morning.",
         "blocks": [{"task_id": "a", "title": null, "start_time": "09:00", "minutes": 60, "reason": "due today"},
                    {"task_id": null, "title": "Lunch", "start_time": "12:00", "minutes": 45},
                    {"task_id": "b", "start_time": "25:00", "minutes": 30}],
         "defer": [{"task_id": "c", "to_date": "2026-12-18", "reason": "no room"}]}
        """
        let plan = try JSONDecoder().decode(PlanProposal.self, from: Data(json.utf8))
        #expect(plan.summary == "Busy morning.")
        // The block with a bad time is dropped, not the whole plan.
        #expect(plan.blocks.map(\.start) == [DueTime("09:00")!, DueTime("12:00")!])
        #expect(plan.blocks[1].title == "Lunch")
        #expect(plan.deferrals == [PlanProposal.Deferral(taskID: "c", toDate: day("2026-12-18"), reason: "no room")])
    }

    @Test func findsThePlanInAnAnswer() {
        let text = """
        Here's the plan:
        ```json
        {"summary": "A {braced} day", "blocks": [{"task_id": "a", "start_time": "10:00", "minutes": 30}], "defer": []}
        ```
        Anything else?
        """
        let plan = PlanProposal.parse(text)
        #expect(plan?.summary == "A {braced} day")
        #expect(plan?.blocks.count == 1)
        #expect(PlanProposal.parse("no plan here") == nil)
    }

    @Test func dropsWhatCantBeApplied() {
        let meeting = CalendarEvent(eventID: "m", title: "Standup", startDate: today, startTime: DueTime("09:30"), endTime: DueTime("10:00"))
        let plan = PlanProposal(summary: "", blocks: [
            .init(taskID: "a", start: DueTime("09:00")!, minutes: 60),       // overlaps the meeting
            .init(taskID: "a", start: DueTime("10:00")!, minutes: 60),       // fine
            .init(taskID: "a", start: DueTime("14:00")!, minutes: 30),       // same task twice
            .init(taskID: "done", start: DueTime("15:00")!, minutes: 30),    // done
            .init(taskID: "step", start: DueTime("15:00")!, minutes: 30),    // a template's step
            .init(taskID: "nope", start: DueTime("15:00")!, minutes: 30),    // doesn't exist
            .init(title: "  ", start: DueTime("16:00")!, minutes: 30),       // no title
            .init(title: "Lunch", start: DueTime("12:00")!, minutes: 2000),  // clamped to 8 hours
            .init(taskID: "b", start: DueTime("23:45")!, minutes: 30),       // runs past midnight
        ], deferrals: [
            .init(taskID: "c", toDate: day("2026-12-17")),
            .init(taskID: "c", toDate: day("2026-12-18")),                   // twice
            .init(taskID: "b", toDate: day("2026-12-16")),                   // not later
            .init(taskID: "a", toDate: day("2026-12-20")),                   // planned today
        ])
        let checked = plan.validated(for: today, snapshot: tasks(), agenda: Agenda(events: [meeting]), now: midnight)
        #expect(checked.blocks.map(\.start) == [DueTime("10:00")!, DueTime("12:00")!])
        #expect(checked.blocks[1].minutes == 480)
        #expect(checked.deferrals.map(\.toDate) == [day("2026-12-17")])
    }

    @Test func plansNothingInThePast() {
        let plan = PlanProposal(summary: "", blocks: [.init(taskID: "a", start: DueTime("09:00")!, minutes: 30), .init(taskID: "b", start: DueTime("15:00")!, minutes: 30)])
        let noon = today.at(DueTime("12:00")!)
        let checked = plan.validated(for: today, snapshot: tasks(), agenda: nil, now: noon)
        #expect(checked.blocks.map(\.taskID) == ["b"])
    }

    @Test func briefListsTheDayAndLeavesOutTemplatesAndDoneTasks() {
        let block = BlockOccurrence(blockID: "x", date: today, start: DueTime("08:00")!, minutes: 60, title: "Gym")
        let brief = PlanBrief(day: today, snapshot: tasks(), agenda: Agenda(blocks: [block]), guidance: "light afternoon", now: midnight)
        #expect(brief.text.contains("2026-12-16 (Wednesday)"))
        #expect(brief.text.contains("08:00-09:00 time block: Gym"))
        #expect(brief.text.contains("light afternoon"))
        #expect(brief.text.contains("id a:"))
        #expect(brief.text.contains("id b:") && brief.text.contains("overdue since 2026-12-14"))
        #expect(brief.text.contains("id c:"))
        #expect(!brief.text.contains("id done:"))
        #expect(!brief.text.contains("id step:"))
    }
}

#if os(macOS)
@Suite struct ClaudeCodePlannerTests {
    @Test func runsReadOnlyWithoutMCP() {
        let planner = ClaudeCodePlanner(executable: URL(filePath: "/x/claude"), notesFolder: nil, model: "sonnet")
        let arguments = planner.arguments
        #expect(arguments.starts(with: ["-p", "--output-format", "json"]))
        #expect(arguments.contains("--strict-mcp-config"))
        #expect(!arguments.contains("Bash") || arguments.firstIndex(of: "Bash")! > arguments.firstIndex(of: "--disallowedTools")!)
        #expect(arguments.suffix(2) == ["--model", "sonnet"])
    }

    @Test func readsItsJSONOutput() throws {
        let output = #"{"type":"result","is_error":false,"result":"```json\n{\"summary\":\"ok\",\"blocks\":[],\"defer\":[]}\n```"}"#
        #expect(try ClaudeCodePlanner.read(Data(output.utf8)).summary == "ok")
        let failed = #"{"type":"result","is_error":true,"result":"Not logged in"}"#
        #expect(throws: ClaudeCodePlanner.Failure.failed("Not logged in")) { try ClaudeCodePlanner.read(Data(failed.utf8)) }
    }

    @Test func asksAboutNotesOnlyWithAFolder() {
        let brief = PlanBrief(day: day("2026-12-16"), snapshot: Snapshot(), agenda: nil, guidance: nil)
        let without = ClaudeCodePlanner(executable: URL(filePath: "/x"), notesFolder: nil)
        let with = ClaudeCodePlanner(executable: URL(filePath: "/x"), notesFolder: URL(filePath: "/tmp"))
        #expect(!without.prompt(brief).contains("notes folder"))
        #expect(with.prompt(brief).contains("notes folder"))
    }

    /// Runs the real agent when TASKDECK_TEST_CLAUDE is set: a short plan
    /// for a made-up day, with no notes.
    @Test(.enabled(if: ProcessInfo.processInfo.environment["TASKDECK_TEST_CLAUDE"] != nil))
    func plansWithTheRealAgent() async throws {
        let today = DueDate(.now).adding(days: 1)
        let snap = snapshot([task("a", due: today.description), task("b", due: today.description)])
        let brief = PlanBrief(day: today, snapshot: snap, agenda: nil, guidance: "Keep it short.")
        let path = try #require(ClaudeCodePlanner.findExecutable())
        let plan = try await ClaudeCodePlanner(executable: path, notesFolder: nil, model: "haiku").plan(brief)
        let checked = plan.validated(for: today, snapshot: snap, agenda: nil)
        print("summary:", checked.summary, "blocks:", checked.blocks.map { "\($0.start) \($0.taskID ?? $0.title ?? "")" })
        #expect(!checked.blocks.isEmpty)
    }
}
#endif
