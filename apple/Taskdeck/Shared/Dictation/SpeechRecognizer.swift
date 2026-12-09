import AVFoundation
import Speech

/// Streams the microphone into the speech recognizer and reports what it hears.
///
/// Everything here runs on the main actor except two callbacks: the audio tap
/// (on the realtime audio thread) and the recognizer's result handler. Neither
/// touches this object's state. The tap captures the request it feeds, and
/// both hand their results to the main actor.
@MainActor
final class SpeechRecognizer {
    enum Failure: LocalizedError {
        case speechDenied, microphoneDenied, unavailable

        var errorDescription: String? {
            switch self {
            case .speechDenied: "Taskdeck isn't allowed to use speech recognition. Turn it on in Privacy & Security settings."
            case .microphoneDenied: "Taskdeck isn't allowed to use the microphone. Turn it on in Privacy & Security settings."
            case .unavailable: "Speech recognition isn't available right now."
            }
        }
    }

    private let recognizer = SFSpeechRecognizer()
    private let engine = AVAudioEngine()
    private var request: SFSpeechAudioBufferRecognitionRequest?
    private var task: SFSpeechRecognitionTask?

    /// Asks for speech recognition and the microphone, the first time only.
    static func requestAccess() async throws {
        // The system answers on a queue of its own. A closure written here would
        // otherwise be main-actor isolated, and Swift traps when it runs off
        // the main thread, so it's marked @Sendable to leave it nonisolated.
        let speech = await withCheckedContinuation { continuation in
            SFSpeechRecognizer.requestAuthorization { @Sendable status in continuation.resume(returning: status) }
        }
        guard speech == .authorized else { throw Failure.speechDenied }
        #if os(iOS)
        let microphone = await AVAudioApplication.requestRecordPermission()
        #else
        let microphone = await AVCaptureDevice.requestAccess(for: .audio)
        #endif
        guard microphone else { throw Failure.microphoneDenied }
    }

    /// Starts listening.
    ///
    /// - Parameters:
    ///   - hints: Words the person is likely to say, such as list names.
    ///   - heard: The whole utterance so far, each time the guess changes.
    ///   - level: Loudness from 0 to 1, for a meter.
    func start(
        hints: [String],
        heard: @escaping @MainActor (String) -> Void,
        level: @escaping @MainActor (Float) -> Void
    ) throws {
        guard let recognizer, recognizer.isAvailable else { throw Failure.unavailable }
        #if os(iOS)
        let session = AVAudioSession.sharedInstance()
        try session.setCategory(.record, mode: .measurement, options: .duckOthers)
        try session.setActive(true, options: .notifyOthersOnDeactivation)
        #endif

        let request = SFSpeechAudioBufferRecognitionRequest()
        request.shouldReportPartialResults = true
        request.addsPunctuation = true
        request.contextualStrings = hints
        // Keep the audio on the device when it can be.
        request.requiresOnDeviceRecognition = recognizer.supportsOnDeviceRecognition
        self.request = request

        let input = engine.inputNode
        input.installTap(onBus: 0, bufferSize: 1024, format: input.outputFormat(forBus: 0), block: Self.tap(feeding: request, level: level))
        engine.prepare()
        try engine.start()

        task = recognizer.recognitionTask(with: request, resultHandler: Self.results(to: heard))
    }

    func stop() {
        guard let request else { return }
        engine.stop()
        engine.inputNode.removeTap(onBus: 0)
        request.endAudio()
        task?.cancel()
        self.request = nil
        task = nil
        #if os(iOS)
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
        #endif
    }

    /// The audio tap. Built outside the main actor because it runs on the
    /// realtime audio thread; it only appends to the request it was given.
    private nonisolated static func tap(
        feeding request: SFSpeechAudioBufferRecognitionRequest,
        level: @escaping @MainActor (Float) -> Void
    ) -> AVAudioNodeTapBlock {
        return { buffer, _ in
            request.append(buffer)
            let loudness = loudness(of: buffer)
            Task { @MainActor in level(loudness) }
        }
    }

    /// The recognizer's result handler. Errors end the task; the pause
    /// detector decides what happens next.
    private nonisolated static func results(
        to heard: @escaping @MainActor (String) -> Void
    ) -> @Sendable (SFSpeechRecognitionResult?, (any Error)?) -> Void {
        { result, _ in
            guard let result else { return }
            let text = result.bestTranscription.formattedString
            Task { @MainActor in heard(text) }
        }
    }

    /// The buffer's RMS level, mapped from -50…0 dB onto 0…1.
    private nonisolated static func loudness(of buffer: AVAudioPCMBuffer) -> Float {
        guard let samples = buffer.floatChannelData?[0], buffer.frameLength > 0 else { return 0 }
        let count = Int(buffer.frameLength)
        var sum: Float = 0
        for index in 0..<count { sum += samples[index] * samples[index] }
        let decibels = 20 * log10(max(sqrt(sum / Float(count)), 1e-6))
        return min(max((decibels + 50) / 50, 0), 1)
    }
}
