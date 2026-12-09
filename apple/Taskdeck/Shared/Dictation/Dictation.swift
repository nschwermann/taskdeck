import Foundation
import Observation
import TaskdeckKit

/// One spoken task: listens, adds what was said once the person pauses, and
/// reports how it went.
@MainActor
@Observable
final class Dictation: Identifiable {
    enum Phase: Equatable {
        case starting, listening, adding
        /// The task was added; the title is as typed (the server tidies it later).
        case added(String)
        case failed(String)
        /// Stopped with nothing to add.
        case cancelled
    }

    private(set) var phase: Phase = .starting
    private(set) var transcript = ""
    /// Microphone loudness, 0 to 1.
    private(set) var level: Float = 0

    private let store: TaskdeckStore
    private let speech = SpeechRecognizer()
    private var detector = PauseDetector()
    private var ticker: Task<Void, Never>?

    init(store: TaskdeckStore) {
        self.store = store
    }

    var isListening: Bool { phase == .listening }
    var isFinished: Bool {
        switch phase {
        case .added, .failed, .cancelled: true
        default: false
        }
    }

    func start() async {
        guard phase == .starting else { return }
        do {
            try await SpeechRecognizer.requestAccess()
            guard phase == .starting else { return }
            let hints = store.snapshot.sortedLists.map(\.name) + store.snapshot.sortedCategories.map(\.name)
            try speech.start(
                hints: hints,
                heard: { [weak self] text in self?.heard(text) },
                level: { [weak self] level in self?.level = level }
            )
        } catch {
            phase = .failed(error.localizedDescription)
            return
        }
        detector = PauseDetector()
        phase = .listening
        ticker = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .milliseconds(150))
                self?.tick()
            }
        }
    }

    /// Adds what's been heard now, without waiting for a pause.
    func finishNow() {
        guard phase == .listening else { return }
        let text = transcript.trimmingCharacters(in: .whitespacesAndNewlines)
        if text.isEmpty { cancel() } else { Task { await add(text) } }
    }

    func cancel() {
        guard !isFinished else { return }
        stopListening()
        phase = .cancelled
    }

    private func heard(_ text: String) {
        guard phase == .listening else { return }
        transcript = text
        detector.heard(text)
    }

    private func tick() {
        guard phase == .listening else { return }
        switch detector.decision() {
        case .keepListening: break
        case .finish(let text): Task { await add(text) }
        case .giveUp: cancel()
        }
    }

    private func add(_ text: String) async {
        guard phase == .listening else { return }
        stopListening()
        phase = .adding
        if let task = await store.quickAdd(text, listID: nil) {
            phase = .added(task.title)
        } else {
            phase = .failed(store.banner ?? "Couldn't add the task.")
        }
    }

    private func stopListening() {
        ticker?.cancel()
        ticker = nil
        speech.stop()
        level = 0
    }
}
