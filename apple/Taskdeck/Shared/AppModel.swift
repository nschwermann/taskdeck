import Foundation
import Observation
import OSLog
import TaskdeckKit
import UserNotifications

/// Who the app is signed in as, and the store for that server.
@MainActor
@Observable
final class AppModel {
    /// The data, once signed in.
    private(set) var store: TaskdeckStore?
    /// Time blocks and calendar events, once signed in.
    private(set) var agenda: AgendaStore?
    /// The server's Google Calendar connection, once signed in.
    private(set) var calendar: CalendarSettings?
    /// The server the app is signed in to.
    private(set) var serverURL: URL?

    private let credentials = CredentialStore()
    private static let log = Logger(subsystem: "Taskdeck", category: "app")
    private var syncLoop: Task<Void, Never>?

    init() {
        if let saved = credentials.load() { open(saved) }
        // Siri or a shortcut added a task: show it now, not at the next sync.
        NotificationCenter.default.addObserver(forName: .taskdeckChangedElsewhere, object: nil, queue: .main) { [weak self] _ in
            Task { @MainActor in await self?.syncNow() }
        }
    }

    /// Checks the server and token, then signs in.
    func signIn(server: String, token: String) async throws {
        let url = try ServerAddress.parse(server)
        let token = token.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !token.isEmpty else { throw SignInError.noToken }
        try await APIRemote(serverURL: url, token: token).verify()
        let signedIn = Credentials(serverURL: url, token: token)
        try credentials.save(signedIn)
        open(signedIn)
        _ = await NotificationReminders.requestAuthorization()
        await store?.sync()
    }

    func signOut() {
        syncLoop?.cancel()
        store?.eraseLocalCopy()
        calendar?.cancelWaiting()
        credentials.clear()
        store = nil
        calendar = nil
        agenda = nil
        serverURL = nil
    }

    /// Pulls now, then every `interval` until stopped.
    func startSyncing(every interval: Duration) {
        syncLoop?.cancel()
        syncLoop = Task { [weak self] in
            while !Task.isCancelled {
                await self?.syncNow()
                try? await Task.sleep(for: interval)
            }
        }
    }

    func stopSyncing() {
        syncLoop?.cancel()
        syncLoop = nil
    }

    func syncNow() async {
        guard let store else { return }
        await store.sync()
        try? await UNUserNotificationCenter.current().setBadgeCount(store.snapshot.dueCount(today: DueDate(.now)))
    }

    private func open(_ credentials: Credentials) {
        serverURL = credentials.serverURL
        let persistence: any SnapshotPersistence
        do {
            persistence = try FilePersistence.forServer(credentials.serverURL)
        } catch {
            // Still usable, just without an offline copy.
            Self.log.error("Keeping tasks in memory only; couldn't open the local copy: \(error)")
            persistence = MemoryPersistence()
        }
        let remote = APIRemote(serverURL: credentials.serverURL, token: credentials.token)
        calendar = CalendarSettings(remote: remote)
        agenda = AgendaStore(remote: remote)
        store = TaskdeckStore(
            remote: remote,
            persistence: persistence,
            reminders: NotificationReminders()
        )
    }
}

enum SignInError: LocalizedError {
    case noToken

    var errorDescription: String? {
        switch self {
        case .noToken: "Paste a token from `taskdeck-server token create`."
        }
    }
}

/// Shows reminders as banners even while the app is in front.
final class NotificationPresenter: NSObject, UNUserNotificationCenterDelegate, Sendable {
    static let shared = NotificationPresenter()

    func userNotificationCenter(
        _ center: UNUserNotificationCenter,
        willPresent notification: UNNotification
    ) async -> UNNotificationPresentationOptions {
        [.banner, .sound, .list]
    }
}
