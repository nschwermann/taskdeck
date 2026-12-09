import Foundation
import Security

/// Where the app finds its server, and the token it signs in with.
public struct Credentials: Equatable, Sendable {
    public var serverURL: URL
    public var token: String

    public init(serverURL: URL, token: String) {
        self.serverURL = serverURL
        self.token = token
    }
}

/// Saves the server URL in user defaults and the token in the Keychain. The
/// token is never written to a file.
public struct CredentialStore: Sendable {
    private let service: String
    private let defaultsKey = "serverURL"

    public init(service: String = "Taskdeck") {
        self.service = service
    }

    public func load() -> Credentials? {
        guard let text = UserDefaults.standard.string(forKey: defaultsKey),
              let url = URL(string: text),
              let token = readToken(account: url.absoluteString)
        else { return nil }
        return Credentials(serverURL: url, token: token)
    }

    public func save(_ credentials: Credentials) throws {
        try writeToken(credentials.token, account: credentials.serverURL.absoluteString)
        UserDefaults.standard.set(credentials.serverURL.absoluteString, forKey: defaultsKey)
    }

    public func clear() {
        if let text = UserDefaults.standard.string(forKey: defaultsKey) {
            SecItemDelete(query(account: text) as CFDictionary)
        }
        UserDefaults.standard.removeObject(forKey: defaultsKey)
    }

    // MARK: Keychain

    /// The data protection keychain (no per-build access prompts on macOS)
    /// needs a signed app with a team. Builds signed to run locally fall back
    /// to the login keychain.
    private func query(account: String) -> [String: Any] {
        var query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
        ]
        if Self.dataProtectionAvailable { query[kSecUseDataProtectionKeychain as String] = true }
        return query
    }

    /// Whether this build may use the data protection keychain.
    private static let dataProtectionAvailable: Bool = {
        let probe: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: "Taskdeck.probe",
            kSecUseDataProtectionKeychain as String: true,
        ]
        return SecItemCopyMatching(probe as CFDictionary, nil) != errSecMissingEntitlement
    }()

    private func readToken(account: String) -> String? {
        var query = query(account: account)
        query[kSecReturnData as String] = true
        query[kSecMatchLimit as String] = kSecMatchLimitOne
        var result: AnyObject?
        guard SecItemCopyMatching(query as CFDictionary, &result) == errSecSuccess,
              let data = result as? Data
        else { return nil }
        return String(data: data, encoding: .utf8)
    }

    private func writeToken(_ token: String, account: String) throws {
        let data = Data(token.utf8)
        let base = query(account: account)
        let status = SecItemUpdate(base as CFDictionary, [kSecValueData as String: data] as CFDictionary)
        if status == errSecItemNotFound {
            var add = base
            add[kSecValueData as String] = data
            add[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlock
            let added = SecItemAdd(add as CFDictionary, nil)
            guard added == errSecSuccess else { throw KeychainError(status: added) }
        } else if status != errSecSuccess {
            throw KeychainError(status: status)
        }
    }
}

/// A Keychain call failed.
public struct KeychainError: LocalizedError {
    public let status: OSStatus

    public var errorDescription: String? {
        let message = SecCopyErrorMessageString(status, nil) as String? ?? "status \(status)"
        return "Couldn't save the token in the Keychain: \(message)"
    }
}
