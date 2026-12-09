import Foundation
import HTTPTypes
import OpenAPIRuntime
import OpenAPIURLSession

// `Client`, `Operations` and `Components` are generated at build time from
// `openapi.yaml` by the swift-openapi-generator plugin.

extension Client {
    /// A client for the Taskdeck server at `serverURL`, sending `token` as a
    /// bearer token on every request.
    public static func taskdeck(serverURL: URL, token: String, session: URLSession = .shared) -> Client {
        Client(
            serverURL: serverURL,
            // The server writes timestamps with milliseconds.
            configuration: Configuration(dateTranscoder: .iso8601WithFractionalSeconds),
            transport: URLSessionTransport(configuration: .init(session: session)),
            middlewares: [BearerAuth(token: token)]
        )
    }
}

/// Adds `Authorization: Bearer <token>` to each request.
struct BearerAuth: ClientMiddleware {
    let token: String

    func intercept(
        _ request: HTTPRequest,
        body: HTTPBody?,
        baseURL: URL,
        operationID: String,
        next: @Sendable (HTTPRequest, HTTPBody?, URL) async throws -> (HTTPResponse, HTTPBody?)
    ) async throws -> (HTTPResponse, HTTPBody?) {
        var request = request
        request.headerFields[.authorization] = "Bearer \(token)"
        return try await next(request, body, baseURL)
    }
}
