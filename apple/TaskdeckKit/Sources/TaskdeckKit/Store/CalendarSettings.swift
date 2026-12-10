import Foundation
import Observation

/// Connecting Google Calendar and choosing which calendars are read.
///
/// The person approves in their browser, and Google sends them back to the
/// server, not the app. So after handing out the link this asks the server
/// every couple of seconds whether the connection went through.
@MainActor
@Observable
public final class CalendarSettings {
    /// The connection, once the server has been asked.
    public private(set) var connection: CalendarConnection?
    /// The account's calendars, while connected.
    public private(set) var calendars: [GoogleCalendar] = []
    /// True while a change is on its way to the server.
    public private(set) var isWorking = false
    /// True while waiting for the person to approve in their browser.
    public private(set) var isWaiting = false
    /// What went wrong last.
    public private(set) var error: String?

    private let remote: any CalendarRemote
    private let pollInterval: Duration
    private let maxPolls: Int
    private var waiting: Task<Void, Never>?

    /// - Parameters:
    ///   - pollInterval: How often to ask whether the connection went through.
    ///   - maxPolls: When to stop asking. Google's link lasts ten minutes.
    public init(remote: any CalendarRemote, pollInterval: Duration = .seconds(2), maxPolls: Int = 300) {
        self.remote = remote
        self.pollInterval = pollInterval
        self.maxPolls = maxPolls
    }

    /// Asks the server for the connection and the calendars.
    public func load() async {
        do {
            let connection = try await remote.calendarConnection()
            self.connection = connection
            error = nil
            guard connection.isUsable else {
                calendars = []
                return
            }
            do {
                calendars = try await remote.calendars()
            } catch {
                fail(error)
                // Asking Google may be what showed that the connection has ended.
                if let now = try? await remote.calendarConnection() { self.connection = now }
            }
        } catch {
            fail(error)
        }
    }

    /// Starts connecting: returns the page to open, and waits for approval.
    public func connect() async -> URL? {
        cancelWaiting()
        guard !isWorking else { return nil }
        isWorking = true
        defer { isWorking = false }
        do {
            let url = try await remote.calendarConnectURL()
            error = nil
            isWaiting = true
            waiting = Task { [weak self, pollInterval, maxPolls] in
                for _ in 0..<maxPolls {
                    try? await Task.sleep(for: pollInterval)
                    guard !Task.isCancelled, let self else { return }
                    if await self.isApproved() { return }
                }
                guard !Task.isCancelled else { return }
                self?.isWaiting = false
                self?.error = "Google's page has expired. Try connecting again."
            }
            return url
        } catch {
            fail(error)
            return nil
        }
    }

    /// Stops waiting for approval.
    public func cancelWaiting() {
        waiting?.cancel()
        waiting = nil
        isWaiting = false
    }

    /// Reads a calendar's events, or stops reading them. Shows at once, and
    /// goes back if the server refuses.
    public func setRead(_ id: GoogleCalendar.ID, _ read: Bool) async {
        guard !isWorking, let connection, let index = calendars.firstIndex(where: { $0.id == id }),
              !calendars[index].isTaskdeck
        else { return }
        isWorking = true
        defer { isWorking = false }
        let before = calendars
        calendars[index].isRead = read
        var ids = connection.readCalendarIDs.filter { $0 != id }
        if read { ids.append(id) }
        do {
            self.connection = try await remote.setReadCalendars(ids)
            error = nil
        } catch {
            calendars = before
            fail(error)
        }
    }

    /// Ends the connection. What's already on the Taskdeck calendar stays.
    public func disconnect() async {
        cancelWaiting()
        guard !isWorking else { return }
        isWorking = true
        defer { isWorking = false }
        do {
            try await remote.disconnectCalendar()
            connection = CalendarConnection(isConnected: false)
            calendars = []
            error = nil
        } catch {
            fail(error)
        }
    }

    /// Asks once whether the connection went through, and loads it if so.
    private func isApproved() async -> Bool {
        // A failed check isn't final: the next one may get through.
        guard let now = try? await remote.calendarConnection(), now.isUsable, !Task.isCancelled else { return false }
        isWaiting = false
        await load()
        return true
    }

    private func fail(_ error: any Error) {
        self.error = (error as? RemoteError)?.errorDescription ?? "Couldn't reach the server."
    }
}
