import Foundation
import Testing
@testable import TaskdeckKit

/// Runs the generated client against a real server. Opt in by pointing it at
/// a throwaway one (see `apple/README.md`):
///
///     TASKDECK_TEST_URL=http://127.0.0.1:8787 TASKDECK_TEST_TOKEN=… swift test
@Suite(.enabled(if: ProcessInfo.processInfo.environment["TASKDECK_TEST_URL"] != nil))
struct APIRemoteTests {
    let remote: APIRemote = {
        let env = ProcessInfo.processInfo.environment
        return APIRemote(serverURL: URL(string: env["TASKDECK_TEST_URL"]!)!, token: env["TASKDECK_TEST_TOKEN"] ?? "")
    }()

    @Test func roundTripsATask() async throws {
        let start = try await remote.changes(since: 0)
        var draft = TaskDraft(title: "Integration \(UUID().uuidString.prefix(6))")
        draft.dueDate = DueDate("2026-12-24")
        draft.dueTime = DueTime("09:30")
        draft.remindAt = Date(timeIntervalSince1970: 1_798_000_000.25)
        draft.priority = 2
        draft.tags = ["test"]
        let created = try await remote.createTask(draft)
        #expect(created.dueDate == draft.dueDate && created.dueTime == draft.dueTime)
        #expect(abs(created.remindAt!.timeIntervalSince(draft.remindAt!)) < 0.01)

        // Clearing sends an explicit null.
        var edited = created
        edited.dueDate = nil
        edited.dueTime = nil
        edited.title = "Renamed"
        let updated = try await remote.updateTask(id: created.id, TaskEditPayload(edit: TaskEdit(from: created, to: edited)))
        #expect(updated.dueDate == nil && updated.dueTime == nil && updated.title == "Renamed")

        #expect(try await remote.completeTask(id: created.id, occurrence: nil).isDone)
        #expect(try await !remote.reopenTask(id: created.id).isDone)

        // A repeating task moves on instead of closing, once per occurrence.
        var weekly = TaskDraft(title: "Take out the trash")
        weekly.recurrence = "every thursday"
        let trash = try await remote.createTask(weekly)
        #expect(trash.recurrence == "every week on thu" && trash.nextDueDate != nil)
        let first = try #require(trash.dueDate)
        let moved = try await remote.completeTask(id: trash.id, occurrence: first)
        #expect(!moved.isDone && moved.dueDate == trash.nextDueDate)
        #expect(try await remote.completeTask(id: trash.id, occurrence: first).dueDate == moved.dueDate)
        #expect(try await remote.skipTask(id: trash.id, occurrence: moved.dueDate).dueDate == moved.nextDueDate)
        try await remote.deleteTask(id: trash.id)

        let changes = try await remote.changes(since: start.cursor)
        #expect(changes.tasks.contains { $0.id == created.id })
        try await remote.deleteTask(id: created.id)
        let afterDelete = try await remote.changes(since: changes.cursor)
        #expect(afterDelete.deleted.contains(created.id))
    }

    @Test func roundTripsATemplateAndARoutine() async throws {
        let template = try await remote.createList(name: "Template \(UUID().uuidString.prefix(6))", template: true)
        #expect(template.isTemplate)
        var step = TaskDraft(title: "Stretch", listID: template.id)
        step.minutes = 20
        let item = try await remote.createTask(step)
        #expect(item.minutes == 20)

        // Clearing a length sends null.
        var shorter = item
        shorter.minutes = nil
        #expect(try await remote.updateTask(id: item.id, TaskEditPayload(edit: TaskEdit(from: item, to: shorter))).minutes == nil)
        _ = try await remote.updateTask(id: item.id, TaskEditPayload(edit: TaskEdit(from: shorter, to: item)))

        let day = DueDate(.now).adding(days: 30)
        let copies = try await remote.applyTemplate(id: template.id, on: day, at: DueTime("07:00"))
        #expect(copies.map(\.title) == ["Stretch"] && copies.first?.dueDate == day && copies.first?.minutes == 20)

        var routine = template
        routine.recurrence = "every weekday"
        routine.startTime = DueTime("07:30")
        let saved = try await remote.updateList(id: template.id, from: template, to: routine)
        #expect(saved.recurrence == "every weekday" && saved.startTime == DueTime("07:30") && saved.nextRun != nil)
        var plain = saved
        plain.recurrence = nil
        plain.startTime = nil
        let ended = try await remote.updateList(id: template.id, from: saved, to: plain)
        #expect(ended.recurrence == nil && ended.startTime == nil)

        for copy in copies { try await remote.deleteTask(id: copy.id) }
        try await remote.deleteTask(id: item.id)
    }

    @Test func roundTripsATimeBlock() async throws {
        let today = DueDate(.now), days = { today.adding(days: $0) }
        let title = "Focus \(UUID().uuidString.prefix(6))"
        var draft = BlockDraft(title: title, date: days(1), start: DueTime("09:00")!, minutes: 90, isProtected: true, recurrence: "every day")
        try await remote.createBlock(draft)
        func mine() async throws -> [BlockOccurrence] { try await remote.agenda(from: today, to: days(55)).blocks.filter { $0.title.hasPrefix(title) } }

        let first = try #require(try await mine().first)
        #expect(first.date == days(1) && first.minutes == 90 && first.isProtected && first.repeats)
        try await remote.skipBlock(id: first.blockID, on: days(2))
        #expect(try await mine().prefix(2).map(\.date) == [days(1), days(3)])

        // Clearing sends an explicit null.
        let block = try await remote.block(id: first.blockID)
        draft = block.draft
        draft.recurrence = nil
        draft.isProtected = nil
        draft.start = DueTime("10:30")!
        try await remote.updateBlock(block, to: draft)
        let changed = try await mine()
        #expect(changed.count == 1 && changed.first?.start == DueTime("10:30") && changed.first?.isProtected == false)
        try await remote.deleteBlock(id: first.blockID)
        #expect(try await mine().isEmpty)
    }

    /// The throwaway server has no Google client, so it says so.
    @Test func readsTheCalendarConnection() async throws {
        #expect(try await remote.calendarConnection() == CalendarConnection(isConnected: false))
        await #expect { try await remote.calendarConnectURL() } throws: { error in
            guard case RemoteError.problem(409, _, _) = error else { return false }
            return true
        }
    }

    /// The test server has no Claude key, so planning is off and says so.
    @Test func planningIsOffWithoutAKey() async throws {
        #expect(try await remote.planningAvailable() == false)
        await #expect {
            _ = try await remote.planDay(DueDate(.now), guidance: "light day")
        } throws: { error in
            if case RemoteError.problem(let status, _, _) = error { return status == 503 }
            return false
        }
    }

    @Test func rejectsABadToken() async {
        let env = ProcessInfo.processInfo.environment
        let bad = APIRemote(serverURL: URL(string: env["TASKDECK_TEST_URL"]!)!, token: "nope")
        await #expect(throws: RemoteError.unauthorized) { try await bad.changes(since: 0) }
    }
}
