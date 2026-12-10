import Foundation
import TaskdeckAPI

/// The server's Google Calendar endpoints, as ``CalendarSettings`` sees them.
public protocol CalendarRemote: Sendable {
    func calendarConnection() async throws -> CalendarConnection
    /// Google's approval page, good for ten minutes.
    func calendarConnectURL() async throws -> URL
    func calendars() async throws -> [GoogleCalendar]
    /// Replaces the calendars whose events are read.
    func setReadCalendars(_ ids: [String]) async throws -> CalendarConnection
    func disconnectCalendar() async throws
}

extension APIRemote: CalendarRemote {
    public func calendarConnection() async throws -> CalendarConnection {
        switch try await client.getCalendarStatus() {
        case .ok(let response): return CalendarConnection(try response.body.json)
        case .unauthorized: throw RemoteError.unauthorized
        case .undocumented(let status, _): throw RemoteError.unexpected(status: status)
        }
    }

    public func calendarConnectURL() async throws -> URL {
        switch try await client.connectCalendar() {
        case .ok(let response):
            let text = try response.body.json.url
            guard let url = URL(string: text), url.scheme == "https" else {
                throw RemoteError.problem(status: 0, title: "The server sent a bad link to Google", detail: nil)
            }
            return url
        case .unauthorized: throw RemoteError.unauthorized
        case .conflict(let r): throw try Self.problem(r.body.applicationProblemJson)
        case .undocumented(let status, _): throw RemoteError.unexpected(status: status)
        }
    }

    public func calendars() async throws -> [GoogleCalendar] {
        switch try await client.listCalendars() {
        case .ok(let response): return try response.body.json.map(GoogleCalendar.init)
        case .unauthorized: throw RemoteError.unauthorized
        case .conflict(let r): throw try Self.problem(r.body.applicationProblemJson)
        case .badGateway(let r): throw try Self.problem(r.body.applicationProblemJson)
        case .undocumented(let status, _): throw RemoteError.unexpected(status: status)
        }
    }

    public func setReadCalendars(_ ids: [String]) async throws -> CalendarConnection {
        switch try await client.setReadCalendars(body: .json(.init(calendarIds: ids))) {
        case .ok(let response): return CalendarConnection(try response.body.json)
        case .unauthorized: throw RemoteError.unauthorized
        case .badRequest(let r): throw try Self.problem(r.body.applicationProblemJson)
        case .forbidden(let r): throw try Self.problem(r.body.applicationProblemJson)
        case .conflict(let r): throw try Self.problem(r.body.applicationProblemJson)
        case .unprocessableContent(let r): throw try Self.problem(r.body.applicationProblemJson)
        case .undocumented(let status, _): throw RemoteError.unexpected(status: status)
        }
    }

    public func disconnectCalendar() async throws {
        switch try await client.disconnectCalendar() {
        case .noContent: return
        case .unauthorized: throw RemoteError.unauthorized
        case .forbidden(let r): throw try Self.problem(r.body.applicationProblemJson)
        case .conflict(let r): throw try Self.problem(r.body.applicationProblemJson)
        case .undocumented(let status, _): throw RemoteError.unexpected(status: status)
        }
    }
}

extension CalendarConnection {
    init(_ status: Components.Schemas.CalendarStatus) {
        self.init(
            isConnected: status.connected, email: status.email, readCalendarIDs: status.readCalendarIds,
            lastSync: status.lastSyncAt, lastError: status.lastError
        )
    }
}

extension GoogleCalendar {
    init(_ calendar: Components.Schemas.CalendarInfo) {
        self.init(
            id: calendar.id, name: calendar.name, color: calendar.color, isPrimary: calendar.primary,
            isRead: calendar.read, isTaskdeck: calendar.taskdeck
        )
    }
}
