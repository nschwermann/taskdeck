import Foundation
import Testing
@testable import TaskdeckKit

@MainActor
@Suite struct StoreTests {
    @Test func syncAppliesChangesAndPersists() async {
        let remote = FakeRemote()
        var changes = ChangeSet(cursor: 7)
        changes.tasks = [task("a")]
        await remote.queue(changes)
        let persistence = MemoryPersistence()
        let store = TaskdeckStore(remote: remote, persistence: persistence)
        await store.sync()
        #expect(store.task("a") != nil)
        #expect(persistence.load()?.cursor == 7)
        #expect(await remote.calls == ["changes 0"])
    }

    @Test func pullsAgainSoonAfterAddingSoTheTidiedTaskShows() async throws {
        let remote = FakeRemote()
        let store = TaskdeckStore(remote: remote, persistence: MemoryPersistence(snapshot([])),
                                  followUpSyncs: [.milliseconds(20)])
        let added = try #require(await store.add(TaskDraft(title: "dentist tmrw", listID: nil)))
        // What the server's curator would send back.
        var tidied = added
        tidied.title = "Dentist"
        tidied.dueDate = day("2026-12-09")
        var changes = ChangeSet(cursor: 2)
        changes.tasks = [tidied]
        await remote.queue(changes)
        for _ in 0..<100 where store.task(added.id)?.title != "Dentist" {
            try await Task.sleep(for: .milliseconds(10))
        }
        #expect(store.task(added.id)?.title == "Dentist")
        #expect(store.task(added.id)?.dueDate == day("2026-12-09"))
    }

    @Test func startsFromTheSavedCopy() {
        let store = TaskdeckStore(remote: FakeRemote(), persistence: MemoryPersistence(snapshot([task("cached")])))
        #expect(store.task("cached") != nil)
    }

    @Test func quickAddResolvesKnownSlugsAndKeepsUnknownOnesAsTags() async {
        var snap = snapshot([])
        snap.projects["p1"] = Project(id: "p1", slug: "home", name: "Home")
        let remote = FakeRemote()
        let store = TaskdeckStore(remote: remote, persistence: MemoryPersistence(snap))
        let added = await store.quickAdd("Fix sink #proj/home #proj/nope", listID: nil)
        // The last #proj/ wins; "nope" doesn't exist, so it becomes a tag.
        #expect(added?.projectID == nil)
        #expect(added?.tags == ["nope"])
        let second = await store.quickAdd("Fix door #proj/home", listID: nil)
        #expect(second?.projectID == "p1")
        #expect(second?.listID == "inbox")
    }

    @Test func quickAddUsesTheDefaultDueOnlyWhenTheLineNamesNoDate() async {
        let store = TaskdeckStore(remote: FakeRemote(), persistence: MemoryPersistence(snapshot([])), followUpSyncs: [])
        let now = Date(timeIntervalSince1970: 1_765_000_000)
        let tomorrow = DueDate(now).adding(days: 1)
        let plain = await store.quickAdd("Water plants", listID: nil, defaultDue: tomorrow, now: now)
        #expect(plain?.dueDate == tomorrow)
        let dated = await store.quickAdd("Water plants @today", listID: nil, defaultDue: tomorrow, now: now)
        #expect(dated?.dueDate == DueDate(now))
    }

    @Test func quickAddSendsARepeatAndThePickedList() async {
        let store = TaskdeckStore(remote: FakeRemote(), persistence: MemoryPersistence(snapshot([])), followUpSyncs: [])
        let now = Date(timeIntervalSince1970: 1_765_000_000)
        let added = await store.quickAdd("Water plants every sunday at 9am", listID: "home", defaultDue: DueDate(now), now: now)
        #expect(added?.title == "Water plants")
        #expect(added?.recurrence == "every week on sun")
        #expect(added?.dueTime == DueTime("09:00"))
        #expect(added?.listID == "home")
        // The rule's first Sunday, not the view's default day.
        #expect(added.map { RepeatRule.weekday(of: $0.dueDate!) } == 6)
    }

    @Test func completingARepeatingTaskMovesItOnAndSendsTheOccurrence() async {
        let today = DueDate(.now)
        var trash = task("trash", due: today.description)
        trash.recurrence = "every week on thu"
        trash.nextDueDate = today.adding(days: 7)
        let remote = FakeRemote(tasks: [trash])
        let store = TaskdeckStore(remote: remote, persistence: MemoryPersistence(snapshot([trash])), followUpSyncs: [])
        await store.setDone("trash", true)
        #expect(store.task("trash")?.isDone == false)
        #expect(store.task("trash")?.dueDate == today.adding(days: 7))
        await store.skip("trash")
        #expect(store.task("trash")?.dueDate == today.adding(days: 14))
        #expect(await remote.calls.filter { !$0.hasPrefix("changes") } == ["complete trash \(today)", "skip trash \(today.adding(days: 7))"])
    }

    @Test func aPlainTaskCantBeSkipped() async {
        let remote = FakeRemote(tasks: [task("a")])
        let store = TaskdeckStore(remote: remote, persistence: MemoryPersistence(snapshot([task("a")])), followUpSyncs: [])
        await store.skip("a")
        #expect(await remote.calls.isEmpty)
    }

    @Test func completingCallsTheEndpointAndKeepsTheResult() async {
        let remote = FakeRemote(tasks: [task("a")])
        let store = TaskdeckStore(remote: remote, persistence: MemoryPersistence(snapshot([task("a")])))
        await store.setDone("a", true)
        #expect(store.task("a")?.isDone == true)
        #expect(await remote.calls == ["complete a"])
    }

    @Test func aRejectedEditRollsBackAndShowsABanner() async {
        let remote = FakeRemote(tasks: [task("a")])
        await remote.failNext(with: RemoteError.problem(status: 422, title: "Invalid", detail: "title is too long"))
        let store = TaskdeckStore(remote: remote, persistence: MemoryPersistence(snapshot([task("a")])))
        var edited = store.task("a")!
        edited.title = "x"
        await store.save(edited)
        #expect(store.task("a")?.title == "a")
        #expect(store.banner == "title is too long")
    }

    @Test func movingListsUsesTheMoveEndpoint() async {
        let remote = FakeRemote(tasks: [task("a")])
        let store = TaskdeckStore(remote: remote, persistence: MemoryPersistence(snapshot([task("a")])))
        var edited = store.task("a")!
        edited.listID = "work"
        edited.title = "renamed"
        await store.save(edited)
        #expect(await remote.calls == ["move a work", "update a"])
        #expect(store.task("a")?.listID == "work")
    }

    @Test func unauthorizedAsksForSignIn() async {
        let remote = FakeRemote(tasks: [task("a")])
        await remote.failNext(with: RemoteError.unauthorized)
        let store = TaskdeckStore(remote: remote, persistence: MemoryPersistence(snapshot([task("a")])))
        await store.delete("a")
        #expect(store.needsSignIn)
        #expect(store.task("a") != nil)
    }

    @Test func theStatusShowsTheLastSave() async {
        let remote = FakeRemote(tasks: [task("a")])
        let store = TaskdeckStore(remote: remote, persistence: MemoryPersistence(snapshot([task("a")])))
        #expect(store.syncStatus == .notYet)
        var edited = store.task("a")!
        edited.title = "renamed"
        await store.save(edited)
        #expect(store.savesInFlight == 0)
        guard case .upToDate = store.syncStatus else {
            Issue.record("expected up to date, got \(store.syncStatus)")
            return
        }
    }

    @Test func anUnreachableServerShowsOfflineWithoutABanner() async {
        let remote = FakeRemote()
        await remote.failNextPull(with: URLError(.notConnectedToInternet))
        let store = TaskdeckStore(remote: remote, persistence: MemoryPersistence(snapshot([])))
        await store.sync()
        #expect(store.syncStatus == .offline)
        #expect(store.banner == nil)
        await store.sync()
        guard case .upToDate = store.syncStatus else {
            Issue.record("expected up to date, got \(store.syncStatus)")
            return
        }
    }
}
