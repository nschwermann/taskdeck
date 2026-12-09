import Foundation

/// Decides when someone dictating a task has finished: once they've said
/// something and then paused, or if they never start.
///
/// Feed it each partial transcript as it arrives, and ask it on a timer.
public struct PauseDetector: Sendable {
    /// What to do with what's been heard so far.
    public enum Decision: Equatable, Sendable {
        case keepListening
        /// They spoke, then paused for ``pause``: add the task.
        case finish(String)
        /// Nothing was said within ``patience``: give up.
        case giveUp
    }

    /// How long a silence after speech ends the dictation.
    public let pause: Duration
    /// How long to wait for the first word.
    public let patience: Duration

    private let started: ContinuousClock.Instant
    private var transcript = ""
    private var lastHeard: ContinuousClock.Instant?

    public init(pause: Duration = .seconds(1.6), patience: Duration = .seconds(8), now: ContinuousClock.Instant = .now) {
        self.pause = pause
        self.patience = patience
        self.started = now
    }

    /// Records the recognizer's latest guess at the whole utterance.
    public mutating func heard(_ text: String, at now: ContinuousClock.Instant = .now) {
        let text = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard text != transcript else { return }
        transcript = text
        if !text.isEmpty { lastHeard = now }
    }

    public func decision(at now: ContinuousClock.Instant = .now) -> Decision {
        if let lastHeard, !transcript.isEmpty {
            return now - lastHeard >= pause ? .finish(transcript) : .keepListening
        }
        return now - started >= patience ? .giveUp : .keepListening
    }
}
