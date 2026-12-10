import Foundation

/// The server's connection to Google Calendar.
public struct CalendarConnection: Equatable, Sendable {
    public var isConnected: Bool
    /// The connected Google account.
    public var email: String?
    /// The calendars whose events are read.
    public var readCalendarIDs: [String]
    /// When time blocks were last written to Google.
    public var lastSync: Date?
    /// What went wrong last, if the last sync failed.
    public var lastError: String?

    public init(isConnected: Bool, email: String? = nil, readCalendarIDs: [String] = [], lastSync: Date? = nil, lastError: String? = nil) {
        self.isConnected = isConnected
        self.email = email
        self.readCalendarIDs = readCalendarIDs
        self.lastSync = lastSync
        self.lastError = lastError
    }

    /// Google no longer accepts the connection; the person has to approve again.
    public var needsReconnect: Bool { isConnected && lastError == "reconnect needed" }
    /// Connected, and Google accepts it.
    public var isUsable: Bool { isConnected && !needsReconnect }
}

/// One of the person's Google calendars.
public struct GoogleCalendar: Identifiable, Equatable, Sendable {
    public let id: String
    public var name: String
    /// Its colour in Google Calendar, as `#rrggbb`.
    public var color: String?
    /// The account's main calendar.
    public var isPrimary: Bool
    /// Whether its events are read.
    public var isRead: Bool
    /// The calendar time blocks are written to. It's never read.
    public var isTaskdeck: Bool

    public init(id: String, name: String, color: String? = nil, isPrimary: Bool = false, isRead: Bool = false, isTaskdeck: Bool = false) {
        self.id = id
        self.name = name
        self.color = color
        self.isPrimary = isPrimary
        self.isRead = isRead
        self.isTaskdeck = isTaskdeck
    }
}
