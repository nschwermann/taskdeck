import Foundation

/// Where the local copy of the data lives between launches.
public protocol SnapshotPersistence: Sendable {
    func load() -> Snapshot?
    func save(_ snapshot: Snapshot) throws
    func erase() throws
}

/// Keeps the snapshot as a JSON file. For one person's tasks this is a few
/// hundred kilobytes at most, and reading it is faster than any database open.
public struct FilePersistence: SnapshotPersistence {
    public let url: URL

    public init(url: URL) {
        self.url = url
    }

    /// The cache file for `serverURL` in Application Support, one per server.
    public static func forServer(_ serverURL: URL) throws -> FilePersistence {
        let folder = try FileManager.default
            .url(for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true)
            .appending(path: "Taskdeck", directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let name = (serverURL.host() ?? "server").replacingOccurrences(of: ":", with: "_")
        return FilePersistence(url: folder.appending(path: "\(name).json"))
    }

    public func load() -> Snapshot? {
        guard let data = try? Data(contentsOf: url) else { return nil }
        // A cache from an older build that no longer decodes is just refetched.
        return try? JSONDecoder().decode(Snapshot.self, from: data)
    }

    public func save(_ snapshot: Snapshot) throws {
        try JSONEncoder().encode(snapshot).write(to: url, options: [.atomic, .completeFileProtection])
    }

    public func erase() throws {
        if FileManager.default.fileExists(atPath: url.path()) { try FileManager.default.removeItem(at: url) }
    }
}

/// Keeps the snapshot in memory, for tests and previews.
public final class MemoryPersistence: SnapshotPersistence, @unchecked Sendable {
    private let lock = NSLock()
    private var stored: Snapshot?

    public init(_ snapshot: Snapshot? = nil) {
        stored = snapshot
    }

    public func load() -> Snapshot? { lock.withLock { stored } }
    public func save(_ snapshot: Snapshot) throws { lock.withLock { stored = snapshot } }
    public func erase() throws { lock.withLock { stored = nil } }
}
