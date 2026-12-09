import SwiftUI
import TaskdeckKit

/// Listens for a task and shows what's heard. Used by the Mac's floating
/// panel and the iPhone's dictation sheet.
struct DictationView: View {
    let dictation: Dictation
    /// Called once there's nothing more to show.
    let close: () -> Void

    var body: some View {
        VStack(spacing: 14) {
            HStack(alignment: .center, spacing: 14) {
                indicator
                VStack(alignment: .leading, spacing: 4) {
                    Text(headline).font(.headline)
                    Text(detail)
                        .font(.title3)
                        .foregroundStyle(dictation.transcript.isEmpty ? .secondary : .primary)
                        .lineLimit(3)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
            }
            if dictation.isListening {
                HStack {
                    Button("Cancel", role: .cancel) { dictation.cancel() }
                        .keyboardShortcut(.cancelAction)
                    Spacer()
                    Text("Adds when you pause").font(.caption).foregroundStyle(.secondary)
                    Spacer()
                    Button("Add") { dictation.finishNow() }
                        .keyboardShortcut(.defaultAction)
                        .disabled(dictation.transcript.isEmpty)
                }
            }
        }
        .padding(20)
        .task { await dictation.start() }
        .task(id: dictation.phase) {
            switch dictation.phase {
            case .added: try? await Task.sleep(for: .seconds(1.2))
            case .cancelled: break
            case .failed: try? await Task.sleep(for: .seconds(4))
            default: return
            }
            guard !Task.isCancelled else { return }
            close()
        }
        .onDisappear { dictation.cancel() }
    }

    @ViewBuilder
    private var indicator: some View {
        ZStack {
            Circle()
                .fill(.tint.opacity(0.18))
                .scaleEffect(1 + CGFloat(dictation.level) * 0.6)
                .animation(.easeOut(duration: 0.12), value: dictation.level)
            Image(systemName: symbol)
                .font(.title.weight(.semibold))
                .foregroundStyle(symbolStyle)
                .contentTransition(.symbolEffect(.replace))
        }
        .frame(width: 56, height: 56)
    }

    private var symbol: String {
        switch dictation.phase {
        case .added: "checkmark.circle.fill"
        case .failed: "exclamationmark.triangle.fill"
        case .adding: "arrow.up.circle.fill"
        default: "mic.fill"
        }
    }

    private var symbolStyle: AnyShapeStyle {
        switch dictation.phase {
        case .added: AnyShapeStyle(.green)
        case .failed: AnyShapeStyle(.orange)
        default: AnyShapeStyle(.tint)
        }
    }

    private var headline: String {
        switch dictation.phase {
        case .starting: "Getting ready…"
        case .listening: "Listening"
        case .adding: "Adding…"
        case .added: "Added"
        case .failed: "Couldn't add it"
        case .cancelled: "Cancelled"
        }
    }

    private var detail: String {
        switch dictation.phase {
        case .failed(let message): message
        case .added(let title): title
        default: dictation.transcript.isEmpty ? "Say a task, like “remind me to call Sam at 5”" : dictation.transcript
        }
    }
}
