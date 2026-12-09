import AVFoundation
import Speech

/// Streams the microphone into the speech recognizer and reports what it hears.
///
/// The audio tap and the recognizer call back on their own threads, so this
/// lives outside the main actor and hands every result to it. It is only
/// started and stopped from the main actor.
final class SpeechRecognizer: @unchecked Sendable {
    enum Failure: LocalizedError {
        case speechDenied, microphoneDenied, unavailable

        var errorDescription: String? {
            switch self {
            case .speechDenied: "Taskdeck isn't allowed to use speech recognition. Turn it on in Settings › Privacy & Security."
            case .microphoneDenied: "Taskdeck isn't allowed to use the microphone. Turn it on in Settings › Privacy & Security."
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
        let speech = await withCheckedContinuation { continuation in
            SFSpeechRecognizer.requestAuthorization { continuation.resume(returning: $0) }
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
        input.installTap(onBus: 0, bufferSize: 1024, format: input.outputFormat(forBus: 0)) { [weak self] buffer, _ in
            self?.request?.append(buffer)
            let loudness = Self.loudness(of: buffer)
            Task { @MainActor in level(loudness) }
        }
        engine.prepare()
        try engine.start()

        task = recognizer.recognitionTask(with: request) { result, _ in
            // Errors end the task; the pause detector decides what happens next.
            guard let result else { return }
            let text = result.bestTranscription.formattedString
            Task { @MainActor in heard(text) }
        }
    }

    func stop() {
        guard request != nil else { return }
        engine.stop()
        engine.inputNode.removeTap(onBus: 0)
        request?.endAudio()
        task?.cancel()
        request = nil
        task = nil
        #if os(iOS)
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
        #endif
    }

    /// The buffer's RMS level, mapped from -50…0 dB onto 0…1.
    private static func loudness(of buffer: AVAudioPCMBuffer) -> Float {
        guard let samples = buffer.floatChannelData?[0], buffer.frameLength > 0 else { return 0 }
        let count = Int(buffer.frameLength)
        var sum: Float = 0
        for index in 0..<count { sum += samples[index] * samples[index] }
        let decibels = 20 * log10(max(sqrt(sum / Float(count)), 1e-6))
        return min(max((decibels + 50) / 50, 0), 1)
    }
}
