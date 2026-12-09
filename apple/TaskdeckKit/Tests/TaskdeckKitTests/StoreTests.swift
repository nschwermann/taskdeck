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
}
