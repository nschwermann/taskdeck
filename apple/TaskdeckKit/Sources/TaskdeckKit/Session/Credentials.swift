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
/// token is never written to a file, and stays out of device backups.
public struct CredentialStore: Sendable {
    private let service: String
    private let defaultsSuite: String?
    private let defaultsKey = "serverURL"

    /// - Parameters:
    ///   - service: The Keychain service the token is saved under.
    ///   - defaultsSuite: The user defaults suite the server URL is saved in;
    ///     `nil` for the app's own.
    public init(service: String = "Taskdeck", defaultsSuite: String? = nil) {
        self.service = service
        self.defaultsSuite = defaultsSuite
    }

    private var defaults: UserDefaults {
        defaultsSuite.flatMap(UserDefaults.init(suiteName:)) ?? .standard
    }

    public func load() -> Credentials? {
        guard let text = defaults.string(forKey: defaultsKey),
              let url = URL(string: text),
              let token = readToken(account: url.absoluteString)
        else { return nil }
        return Credentials(serverURL: url, token: token)
    }

    public func save(_ credentials: Credentials) throws {
        try writeToken(credentials.token, account: credentials.serverURL.absoluteString)
        defaults.set(credentials.serverURL.absoluteString, forKey: defaultsKey)
    }

    public func clear() {
        if let text = defaults.string(forKey: defaultsKey) {
            deleteToken(account: text)
        }
        defaults.removeObject(forKey: defaultsKey)
    }

    // MARK: Keychain

    /// The data protection keychain avoids per-build access prompts on macOS,
    /// but only a build signed with a team may use it. A build signed to run
    /// locally gets `errSecMissingEntitlement` there and uses the login
    /// keychain instead, so every call tries both, in that order.
    private static let keychains = [true, false]

    private func query(account: String, dataProtection: Bool) -> [String: Any] {
        var query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
        ]
        if dataProtection { query[kSecUseDataProtectionKeychain as String] = true }
        return query
    }

    private func readToken(account: String) -> String? {
        for dataProtection in Self.keychains {
            var query = query(account: account, dataProtection: dataProtection)
            query[kSecReturnData as String] = true
            query[kSecMatchLimit as String] = kSecMatchLimitOne
            var result: AnyObject?
            if SecItemCopyMatching(query as CFDictionary, &result) == errSecSuccess, let data = result as? Data {
                return String(data: data, encoding: .utf8)
            }
        }
        return nil
    }

    private func writeToken(_ token: String, account: String) throws {
        var status = errSecMissingEntitlement
        for dataProtection in Self.keychains where status == errSecMissingEntitlement {
            status = upsert(Data(token.utf8), query(account: account, dataProtection: dataProtection))
        }
        guard status == errSecSuccess else { throw KeychainError(status: status) }
    }

    private func upsert(_ data: Data, _ base: [String: Any]) -> OSStatus {
        let status = SecItemUpdate(base as CFDictionary, [kSecValueData as String: data] as CFDictionary)
        guard status == errSecItemNotFound else { return status }
        var add = base
        add[kSecValueData as String] = data
        add[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
        return SecItemAdd(add as CFDictionary, nil)
    }

    private func deleteToken(account: String) {
        for dataProtection in Self.keychains {
            SecItemDelete(query(account: account, dataProtection: dataProtection) as CFDictionary)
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
