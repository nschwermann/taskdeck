import AppKit
import SwiftUI
import TaskdeckKit

/// The floating panel the dictation hotkey opens, like Spotlight's: it takes
/// the keyboard without bringing Taskdeck to the front, so whatever you were
/// doing is still there when it closes.
@MainActor
final class DictationPanel {
    private let model: AppModel
    private var panel: NSPanel?
    private var dictation: Dictation?

    init(model: AppModel) {
        self.model = model
    }

    /// Opens the panel, or, if it's already listening, adds what's been heard.
    func toggle() {
        if let dictation, panel != nil {
            dictation.isListening ? dictation.finishNow() : close()
            return
        }
        show()
    }

    func show() {
        guard let store = model.store else {
            NSSound.beep()
            return
        }
        let dictation = Dictation(store: store)
        let view = DictationView(dictation: dictation) { [weak self] in self?.close() }
            .frame(width: 520)
            .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 18))

        let panel = KeyPanel(
            contentRect: NSRect(x: 0, y: 0, width: 520, height: 140),
            styleMask: [.nonactivatingPanel, .borderless],
            backing: .buffered,
            defer: false
        )
        panel.isFloatingPanel = true
        panel.level = .floating
        panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hasShadow = true
        panel.isMovableByWindowBackground = true
        panel.hidesOnDeactivate = false
        panel.contentView = NSHostingView(rootView: view)
        panel.onCancel = { [weak dictation] in dictation?.cancel() }
        panel.setContentSize(panel.contentView?.fittingSize ?? panel.frame.size)
        if let screen = NSScreen.main?.visibleFrame {
            let size = panel.frame.size
            panel.setFrameOrigin(NSPoint(x: screen.midX - size.width / 2, y: screen.maxY - screen.height * 0.22 - size.height))
        }
        panel.makeKeyAndOrderFront(nil)

        self.panel = panel
        self.dictation = dictation
    }

    func close() {
        dictation?.cancel()
        panel?.orderOut(nil)
        panel = nil
        dictation = nil
    }
}

/// A borderless panel that can take the keyboard, and reports Esc.
private final class KeyPanel: NSPanel {
    var onCancel: (() -> Void)?

    override var canBecomeKey: Bool { true }

    override func cancelOperation(_ sender: Any?) {
        onCancel?()
    }
}
