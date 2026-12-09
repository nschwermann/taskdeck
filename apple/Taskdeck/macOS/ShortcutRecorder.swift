import AppKit
import SwiftUI

/// A button that records the next key combination pressed.
struct ShortcutRecorder: View {
    @Binding var shortcut: KeyShortcut?
    @State private var monitor: Any?

    var body: some View {
        HStack(spacing: 6) {
            Button(monitor == nil ? (shortcut?.display ?? "Record Shortcut") : "Type a shortcut…") {
                monitor == nil ? record() : stop()
            }
            .monospacedDigit()
            if shortcut != nil, monitor == nil {
                Button { shortcut = nil } label: { Image(systemName: "xmark.circle.fill") }
                    .buttonStyle(.borderless)
                    .foregroundStyle(.secondary)
                    .help("Turn off the shortcut")
            }
        }
        .onDisappear(perform: stop)
    }

    private func record() {
        monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { event in
            if event.keyCode == 53 { // Esc
                stop()
            } else if let recorded = KeyShortcut(event: event) {
                shortcut = recorded
                stop()
            } else {
                NSSound.beep()
            }
            return nil
        }
    }

    private func stop() {
        if let monitor { NSEvent.removeMonitor(monitor) }
        monitor = nil
    }
}
