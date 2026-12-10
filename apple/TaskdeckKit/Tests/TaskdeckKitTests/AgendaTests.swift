import Foundation
import TaskdeckAPI
import Testing
@testable import TaskdeckKit

private func time(_ text: String) -> DueTime { DueTime(text)! }

private func event(_ title: String, _ date: String, _ start: String? = nil, to end: String? = nil, endDate: String? = nil, busy: Bool = true) -> CalendarEvent {
    CalendarEvent(
        eventID: title, title: title, startDate: day(date), startTime: start.map(time),
        endDate: endDate.map(day), endTime: end.map(time), isBusy: busy
    )
}

private func block(_ title: String, _ date: String, _ start: String, _ minutes: Int, task: String? = nil) -> BlockOccurrence {
    BlockOccurrence(blockID: title, date: day(date), start: time(start), minutes: minutes, title: title, taskID: task)
}

struct AgendaTests {
    @Test func aDaysScheduleIsAllDayEventsThenByTime() {
        let agenda = Agenda(
            blocks: [block("focus", "2026-12-10", "10:00", 120), block("other day", "2026-12-11", "08:00", 30)],
            events: [event("late", "2026-12-10", "15:00", to: "16:00"), event("standup", "2026-12-10", "09:00", to: "09:15"), event("holiday", "2026-12-10")]
        )
        #expect(agenda.schedule(on: day("2026-12-10")).map(\.title) == ["holiday", "standup", "focus", "late"])
    }

    @Test func longEventsShowOnEachDayTheyCover() {
        let trip = event("trip", "2026-12-10", endDate: "2026-12-12")
        #expect(trip.minutes(on: day("2026-12-12")) == 0..<1440 && trip.minutes(on: day("2026-12-13")) == nil)

        let flight = event("flight", "2026-12-10", "22:00", to: "06:30", endDate: "2026-12-11")
        #expect(flight.minutes(on: day("2026-12-10")) == 1320..<1440)
        #expect(flight.minutes(on: day("2026-12-11")) == 0..<390)

        let party = event("party", "2026-12-10", "20:00", to: "00:00", endDate: "2026-12-11")
        #expect(party.minutes(on: day("2026-12-10")) == 1200..<1440)
        #expect(party.minutes(on: day("2026-12-11")) == nil, "it ended at midnight")
    }

    @Test func findsTheFirstFreeGap() {
        let agenda = Agenda(
            blocks: [block("focus", "2026-12-10", "10:00", 60)],
            events: [
                event("birthday", "2026-12-10"),
                event("standup", "2026-12-10", "09:15", to: "09:30"),
                event("maybe", "2026-12-10", "11:00", to: "12:00", busy: false),
                event("review", "2026-12-10", "13:00", to: "18:00"),
            ]
        )
        let today = day("2026-12-10")
        #expect(agenda.freeStart(on: today, minutes: 30) == time("09:30"))
        #expect(agenda.freeStart(on: today, minutes: 60) == time("11:00"), "free events can be planned over")
        #expect(agenda.freeStart(on: today, minutes: 60, earliest: time("11:20")) == time("11:30"))
        #expect(agenda.freeStart(on: today, minutes: 60, earliest: time("14:00")) == time("14:00"), "no gap left")
        #expect(agenda.freeStart(on: today, minutes: 60, earliest: time("23:50")) == time("23:00"), "ends by midnight")
        #expect(agenda.freeStart(on: day("2026-12-11"), minutes: 60) == time("09:00"))
    }

    @Test func plansEveryDayWithItsTasks() {
        let snapshot = snapshot([
            task("late", due: "2026-12-09"), task("a", due: "2026-12-10"), task("b", due: "2026-12-10", time: "09:00"),
            task("done", due: "2026-12-10", done: true), task("far", due: "2027-03-01"), task("undated"),
        ])
        let plans = snapshot.dayPlans(from: day("2026-12-10"), count: 3, agenda: nil, calendar: utc)
        #expect(plans.map(\.day) == ["2026-12-10", "2026-12-11", "2026-12-12"].map(day))
        #expect(plans.map { $0.tasks.map(\.id) } == [["b", "a"], [], []])
        #expect(snapshot.overdue(today: day("2026-12-10")).map(\.id) == ["late"])
        #expect(snapshot.due(from: day("2026-12-13")).map(\.id) == ["far"])
    }

    @Test func aBlockNeedsATitleOrATaskAndEndsByMidnight() {
        var draft = BlockDraft(title: " ", date: day("2026-12-10"), start: time("23:00"), minutes: 60)
        #expect(draft.problem != nil)
        draft.taskID = "t"
        #expect(draft.problem == nil)
        draft.minutes = 90
        #expect(draft.problem != nil)
    }

    @Test func aBlockPatchSendsOnlyWhatChangedAndClearsWithNull() throws {
        let old = BlockDraft(taskID: "t", title: "Focus", date: day("2026-12-10"), start: time("09:00"), isProtected: true, recurrence: "every day")
        #expect(BlockPatchBody(from: old, to: old).isEmpty)
        var new = old
        new.start = time("10:30")
        new.isProtected = nil
        new.recurrence = nil
        let patch = BlockPatchBody(from: old, to: new)
        let encoder = JSONEncoder()
        encoder.outputFormatting = .sortedKeys
        let json = String(decoding: try encoder.encode(patch), as: UTF8.self)
        #expect(json == #"{"protected":null,"recurrence":null,"start":"10:30"}"#)
        #expect(try JSONDecoder().decode(BlockPatchBody.self, from: Data(json.utf8)) == patch)
    }
}

/// A server with a scripted agenda.
private actor FakeAgendaRemote: AgendaRemote {
    var current = Agenda()
    var failure: (any Error)?
    var delay: Duration = .zero
    private(set) var calls: [String] = []

    func set(_ agenda: Agenda, after delay: Duration = .zero) { current = agenda; self.delay = delay }
    func fail(with error: (any Error)?) { failure = error }

    func agenda(from first: DueDate, to last: DueDate) async throws -> Agenda {
        if let failure { throw failure }
        let (answer, pause) = (current, delay)
        calls.append("agenda \(first) \(last)")
        if pause > .zero { try? await Task.sleep(for: pause) }
        return answer
    }
    func block(id: String) throws -> TimeBlock {
        if let failure { throw failure }
        return TimeBlock(id: id, draft: BlockDraft(title: id, date: day("2026-12-01"), start: time("09:00"), recurrence: "every day"))
    }
    func createBlock(_ draft: BlockDraft) throws {
        if let failure { throw failure }
        calls.append("create \(draft.title)")
    }
    func updateBlock(_ block: TimeBlock, to draft: BlockDraft) throws {
        if let failure { throw failure }
        calls.append("update \(block.id) \(draft.title)")
    }
    func deleteBlock(id: String) { calls.append("delete \(id)") }
    func skipBlock(id: String, on day: DueDate) { calls.append("skip \(id) \(day)") }
}

@MainActor
struct AgendaStoreTests {
    private let remote = FakeAgendaRemote()
    private let noon = day("2026-12-10").at(time("12:05"))

    @Test func keepsTheLastAnswerWhenAFetchFails() async {
        let store = AgendaStore(remote: remote)
        let agenda = Agenda(events: [event("standup", "2026-12-10", "09:00", to: "09:15")])
        await remote.set(agenda)
        await store.load(now: noon)
        #expect(await remote.calls == ["agenda 2026-12-10 2027-02-03"])

        await remote.fail(with: URLError(.notConnectedToInternet))
        await store.load(now: noon)
        #expect(store.agenda == agenda && store.error == nil)
        await remote.fail(with: RemoteError.unexpected(status: 500))
        await store.load(now: noon)
        #expect(store.agenda == agenda && store.error != nil)
    }

    @Test func aSlowOldAnswerDoesntReplaceANewerOne() async {
        let store = AgendaStore(remote: remote)
        await remote.set(Agenda(calendarError: "old"), after: .milliseconds(60))
        let slow = Task { await store.load(now: noon) }
        while await remote.calls.isEmpty { await Task.yield() }
        await remote.set(Agenda(calendarError: "new"))
        await store.load(now: noon)
        await slow.value
        #expect(store.agenda?.calendarError == "new")
    }

    @Test func aNewBlockStartsInTheNextFreeGap() async {
        let store = AgendaStore(remote: remote)
        await remote.set(Agenda(events: [event("lunch", "2026-12-10", "12:00", to: "13:00")]))
        await store.load(now: noon)
        store.newBlock(for: task("report"), now: noon)
        #expect(store.editing?.draft == BlockDraft(taskID: "report", date: day("2026-12-10"), start: time("13:00")))
        store.newBlock(on: day("2026-12-12"), now: noon)
        #expect(store.editing?.draft.date == day("2026-12-12") && store.editing?.draft.start == time("09:00"))
        store.newBlock(on: day("2026-12-01"), now: noon)
        #expect(store.editing?.draft.date == day("2026-12-10"), "never in the past")
    }

    @Test func savesSkipsAndDeletes() async throws {
        let store = AgendaStore(remote: remote)
        let occurrence = block("gym", "2026-12-11", "09:00", 60)
        try await store.edit(occurrence)
        var request = try #require(store.editing)
        #expect(request.draft.date == day("2026-12-01"), "a repeating block is edited from its first day")
        request.draft.title = " Gym "
        try await store.save(request)
        try await store.save(BlockRequest(block: nil, occurrence: nil, draft: BlockDraft(title: "Focus", date: day("2026-12-10"), start: time("09:00"))))
        try await store.skip(occurrence)
        try await store.delete("gym")
        #expect(await remote.calls.filter { !$0.hasPrefix("agenda") } == ["update gym Gym", "create Focus", "skip gym 2026-12-11", "delete gym"])

        await remote.fail(with: RemoteError.unexpected(status: 500))
        await #expect(throws: RemoteError.self) { try await store.save(request) }
    }
}
