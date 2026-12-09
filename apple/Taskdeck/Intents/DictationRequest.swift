import Foundation
import Observation

/// A request to start dictating a task, from a widget, a control, a shortcut
/// or the Mac's hotkey.
///
/// The Mac app shows its floating panel at once through ``handler``. On
/// iPhone the request waits in ``isPending`` until the main view takes it,
/// which also covers a request that launches the app.
@MainActor
@Observable
final class DictationRequest {
    static let shared = DictationRequest()

    private(set) var isPending = false
    @ObservationIgnored var handler: (@MainActor () -> Void)?

    func request() {
        if let handler { handler() } else { isPending = true }
    }

    /// Returns true, once, if a request is waiting.
    func take() -> Bool {
        defer { isPending = false }
        return isPending
    }
}
