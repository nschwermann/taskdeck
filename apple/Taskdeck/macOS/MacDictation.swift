import Foundation
import Observation

/// The Mac's dictation hotkey and the panel it opens.
@MainActor
@Observable
final class MacDictation {
    /// The hotkey, or `nil` for none. Saved, and registered as it changes.
    var shortcut: KeyShortcut? {
        didSet {
            UserDefaults.standard.set(shortcut?.rawValue ?? "", forKey: Self.defaultsKey)
            register()
        }
    }
    /// True if another app already holds ``shortcut``.
    private(set) var shortcutIsTaken = false

    private static let defaultsKey = "dictationShortcut"
    private let panel: DictationPanel
    @ObservationIgnored private var hotKey: GlobalHotKey?

    init(model: AppModel) {
        panel = DictationPanel(model: model)
        // Unset means the default; an empty string means turned off.
        if let saved = UserDefaults.standard.string(forKey: Self.defaultsKey) {
            shortcut = KeyShortcut(rawValue: saved)
        } else {
            shortcut = .dictateDefault
        }
        hotKey = GlobalHotKey { [weak self] in self?.panel.toggle() }
        register()
        DictationRequest.shared.handler = { [weak self] in self?.panel.show() }
    }

    private func register() {
        shortcutIsTaken = !(hotKey?.register(shortcut) ?? true)
    }
}
