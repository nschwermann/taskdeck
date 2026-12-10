import Foundation
import Testing
@testable import TaskdeckKit

/// A server whose Google connection the test approves or breaks by hand.
private actor FakeCalendarRemote: CalendarRemote {
    var connection = CalendarConnection(isConnected: false)
    var failure: RemoteError?
    private(set) var sentIDs: [[String]] = []

    func approve() { connection = CalendarConnection(isConnected: true, email: "me@example.com", readCalendarIDs: ["me"]) }
    func set(_ connection: CalendarConnection) { self.connection = connection }
    func fail(with error: RemoteError?) { failure = error }

    func calendarConnection() -> CalendarConnection { connection }
    func calendarConnectURL() throws -> URL {
        if let failure { throw failure }
        return URL(string: "https://accounts.example.com/approve")!
    }
    func calendars() throws -> [GoogleCalendar] {
        if let failure {
            connection.lastError = "reconnect needed"
            throw failure
        }
        return [
            GoogleCalendar(id: "me", name: "Me", isPrimary: true, isRead: connection.readCalendarIDs.contains("me")),
            GoogleCalendar(id: "team", name: "Team", isRead: connection.readCalendarIDs.contains("team")),
            GoogleCalendar(id: "blocks", name: "Taskdeck", isTaskdeck: true),
        ]
    }
    func setReadCalendars(_ ids: [String]) throws -> CalendarConnection {
        sentIDs.append(ids)
        if let failure { throw failure }
        connection.readCalendarIDs = ids
        return connection
    }
    func disconnectCalendar() throws {
        if let failure { throw failure }
        connection = CalendarConnection(isConnected: false)
    }
}

@MainActor
struct CalendarSettingsTests {
    private let remote = FakeCalendarRemote()
    private let refused = RemoteError.problem(status: 409, title: "Conflict", detail: "Not set up")

    private func settings(maxPolls: Int = 1000) -> CalendarSettings {
        CalendarSettings(remote: remote, pollInterval: .milliseconds(2), maxPolls: maxPolls)
    }

    /// Waits for background polling to finish, for at most two seconds.
    private func waitUntilDone(_ settings: CalendarSettings) async throws {
        for _ in 0..<1000 where settings.isWaiting || (settings.connection?.isUsable == true && settings.calendars.isEmpty) {
            try await Task.sleep(for: .milliseconds(2))
        }
    }

    @Test func connectingWaitsForApprovalThenLoadsTheCalendars() async throws {
        let settings = settings()
        await settings.load()
        #expect(settings.connection?.isConnected == false && settings.calendars.isEmpty)

        #expect(await settings.connect() != nil)
        #expect(settings.isWaiting)
        await remote.approve()
        try await waitUntilDone(settings)
        #expect(!settings.isWaiting && settings.connection?.email == "me@example.com")
        #expect(settings.calendars.map(\.id) == ["me", "team", "blocks"])
    }

    @Test func reconnectingWaitsUntilGoogleAcceptsItAgain() async throws {
        await remote.set(CalendarConnection(isConnected: true, email: "me@example.com", readCalendarIDs: ["me"], lastError: "reconnect needed"))
        let settings = settings()
        await settings.load()
        #expect(settings.connection?.needsReconnect == true)

        _ = await settings.connect()
        try await Task.sleep(for: .milliseconds(20))
        #expect(settings.isWaiting, "the old, broken connection doesn't count")
        await remote.approve()
        try await waitUntilDone(settings)
        #expect(!settings.isWaiting && settings.connection?.isUsable == true)
    }

    @Test func givesUpWhenNobodyApproves() async throws {
        let settings = settings(maxPolls: 2)
        _ = await settings.connect()
        try await waitUntilDone(settings)
        #expect(!settings.isWaiting && settings.error != nil)
    }

    @Test func saysWhyItCantConnect() async {
        await remote.fail(with: refused)
        let settings = settings()
        #expect(await settings.connect() == nil)
        #expect(!settings.isWaiting && settings.error == "Not set up")
    }

    @Test func choosingCalendarsSendsTheWholeListAndRollsBack() async {
        await remote.approve()
        let settings = settings()
        await settings.load()

        await settings.setRead("team", true)
        #expect(settings.calendars[1].isRead && settings.connection?.readCalendarIDs == ["me", "team"])
        await settings.setRead("me", false)
        #expect(!settings.calendars[0].isRead)
        await settings.setRead("blocks", true)
        #expect(await remote.sentIDs == [["me", "team"], ["team"]], "the Taskdeck calendar is never read")

        await remote.fail(with: refused)
        await settings.setRead("me", true)
        #expect(!settings.calendars[0].isRead && settings.error == "Not set up")
    }

    @Test func noticesThatTheConnectionEnded() async {
        await remote.approve()
        await remote.fail(with: refused)
        let settings = settings()
        await settings.load()
        #expect(settings.connection?.needsReconnect == true && settings.error == "Not set up")
    }

    @Test func disconnectingForgetsTheCalendars() async {
        await remote.approve()
        let settings = settings()
        await settings.load()
        await settings.disconnect()
        #expect(settings.connection?.isConnected == false && settings.calendars.isEmpty)
    }
}
