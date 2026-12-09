import Foundation
import Observation
import TaskdeckKit
import UserNotifications

/// Who the app is signed in as, and the store for that server.
@MainActor
@Observable
final class AppModel {
    /// The data, once signed in.
    private(set) var store: TaskdeckStore?
    /// The server the app is signed in to.
    private(set) var serverURL: URL?

    private let credentials = CredentialStore()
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
        var text = server.trimmingCharacters(in: .whitespacesAndNewlines)
        if !text.contains("://") { text = "https://" + text }
        guard let url = URL(string: text), url.host() != nil else { throw SignInError.badURL }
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
        credentials.clear()
        store = nil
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
        let persistence = (try? FilePersistence.forServer(credentials.serverURL)) ?? nil
        store = TaskdeckStore(
            remote: APIRemote(serverURL: credentials.serverURL, token: credentials.token),
            persistence: persistence.map { $0 as any SnapshotPersistence } ?? MemoryPersistence(),
            reminders: NotificationReminders()
        )
    }
}

enum SignInError: LocalizedError {
    case badURL, noToken

    var errorDescription: String? {
        switch self {
        case .badURL: "That doesn't look like a server address."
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
