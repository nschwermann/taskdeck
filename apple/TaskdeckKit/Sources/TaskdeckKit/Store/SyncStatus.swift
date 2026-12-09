import Foundation

/// What the app is doing with the server, in the order a status line shows it.
public enum SyncStatus: Equatable, Sendable {
    /// A change is on its way to the server.
    case saving
    /// The last call couldn't reach the server.
    case offline
    /// A pull is running.
    case syncing
    /// Everything is saved and pulled; the date is the last contact.
    case upToDate(Date)
    /// Nothing has been pulled or saved since launch.
    case notYet
}
