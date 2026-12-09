import Foundation
import Testing
@testable import TaskdeckKit

/// Uses the real Keychain, under a throwaway service name. Skipped on CI,
/// where runner keychains vary.
@Suite(.enabled(if: ProcessInfo.processInfo.environment["CI"] == nil))
struct CredentialStoreTests {
    let store: CredentialStore
    let defaults: UserDefaults
    let suite = "TaskdeckKitTests-\(UUID().uuidString)"

    init() {
        defaults = UserDefaults(suiteName: suite)!
        store = CredentialStore(service: suite, defaultsSuite: suite)
    }

    @Test func savesLoadsAndClears() throws {
        defer { store.clear(); defaults.removePersistentDomain(forName: suite) }
        #expect(store.load() == nil)
        let credentials = Credentials(serverURL: URL(string: "https://tasks.example.com")!, token: "tdk_test")
        try store.save(credentials)
        #expect(store.load() == credentials)
        // The token never lands in user defaults.
        #expect(!(defaults.dictionaryRepresentation().values.contains { "\($0)".contains("tdk_test") }))

        try store.save(Credentials(serverURL: credentials.serverURL, token: "tdk_rotated"))
        #expect(store.load()?.token == "tdk_rotated")

        store.clear()
        #expect(store.load() == nil)
    }
}
