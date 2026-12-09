import Foundation

/// Turns what someone types as their server into a URL the app will send a
/// token to: `https://` unless the server is on this machine.
public enum ServerAddress {
    public enum Problem: LocalizedError, Equatable {
        case invalid
        /// Plain `http://` to another machine would send the token in the clear.
        case insecure

        public var errorDescription: String? {
            switch self {
            case .invalid: "That doesn't look like a server address."
            case .insecure: "Use https:// for a server on another machine. Plain http:// is only allowed for localhost."
            }
        }
    }

    public static func parse(_ text: String) throws(Problem) -> URL {
        var text = text.trimmingCharacters(in: .whitespacesAndNewlines)
        if !text.contains("://") { text = "https://" + text }
        guard let url = URL(string: text), let host = url.host()?.lowercased(), !host.isEmpty else { throw .invalid }
        switch url.scheme?.lowercased() {
        case "https": return url
        case "http" where isLoopback(host): return url
        case "http": throw .insecure
        default: throw .invalid
        }
    }

    static func isLoopback(_ host: String) -> Bool {
        host == "localhost" || host == "::1" || host == "[::1]" || host.hasPrefix("127.")
    }
}
