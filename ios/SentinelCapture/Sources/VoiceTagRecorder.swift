import AVFoundation
import Foundation
import Speech

/// On-device Walk-and-Talk voice tagging recorder for Sentinel Capture (Swift 6 strict-concurrency clean).
/// Lets users tap the compact Mic button during Room or Yard capture, speak e.g.
/// "Main water shutoff valve, feeds water heater and kitchen", and attach the live transcript
/// directly to the active `.scpkg` at the current 3D ARKit camera pose.
@MainActor
public final class VoiceTagRecorder: ObservableObject {
    @Published public private(set) var isListening: Bool = false
    @Published public private(set) var transcript: String = ""
    @Published public private(set) var statusError: String? = nil

    private var audioEngine: AVAudioEngine?
    private var recognitionRequest: SFSpeechAudioBufferRecognitionRequest?
    private var recognitionTask: SFSpeechRecognitionTask?
    private let speechRecognizer = SFSpeechRecognizer(locale: Locale(identifier: "en-US"))

    public init() {}

    /// Toggles voice capture. When stopping with a non-empty transcript, invokes `onCommit(transcript)`.
    public func toggleListening(onCommit: @escaping @MainActor (String) -> Void) {
        if isListening {
            let captured = stopListening()
            if !captured.isEmpty {
                onCommit(captured)
            }
        } else {
            startListening()
        }
    }

    public func startListening() {
        statusError = nil
        transcript = ""

        Task {
            let speechAuth = await requestSpeechAuthorization()
            guard speechAuth == .authorized else {
                statusError = "Enable Speech Recognition in iOS Settings"
                return
            }
            let micAllowed = await requestMicPermission()
            guard micAllowed else {
                statusError = "Enable Microphone access in iOS Settings"
                return
            }
            beginAudioRecognition()
        }
    }

    @discardableResult
    public func stopListening() -> String {
        let finalText = transcript.trimmingCharacters(in: .whitespacesAndNewlines)
        if let engine = audioEngine {
            engine.stop()
            engine.inputNode.removeTap(onBus: 0)
        }
        recognitionRequest?.endAudio()
        recognitionTask?.cancel()
        audioEngine = nil
        recognitionRequest = nil
        recognitionTask = nil
        isListening = false

        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
        return finalText
    }

    private func beginAudioRecognition() {
        guard let recognizer = speechRecognizer, recognizer.isAvailable else {
            statusError = "Speech recognizer unavailable"
            return
        }

        do {
            let audioSession = AVAudioSession.sharedInstance()
            try audioSession.setCategory(.record, mode: .measurement, options: .duckOthers)
            try audioSession.setActive(true, options: .notifyOthersOnDeactivation)

            let engine = AVAudioEngine()
            let request = SFSpeechAudioBufferRecognitionRequest()
            request.shouldReportPartialResults = true
            if recognizer.supportsOnDeviceRecognition {
                request.requiresOnDeviceRecognition = true
            }

            let inputNode = engine.inputNode
            let recordingFormat = inputNode.outputFormat(forBus: 0)
            inputNode.removeTap(onBus: 0)
            inputNode.installTap(onBus: 0, bufferSize: 1024, format: recordingFormat) { buffer, _ in
                request.append(buffer)
            }

            engine.prepare()
            try engine.start()

            self.audioEngine = engine
            self.recognitionRequest = request
            self.isListening = true

            self.recognitionTask = recognizer.recognitionTask(with: request) { [weak self] result, error in
                let bestText = result?.bestTranscription.formattedString
                let isFinal = result?.isFinal ?? false
                let hasErr = (error != nil)
                Task { @MainActor [weak self] in
                    guard let self else { return }
                    if let bestText, !bestText.isEmpty {
                        self.transcript = bestText
                    }
                    if isFinal || hasErr {
                        if self.isListening && hasErr {
                            self.isListening = false
                        }
                    }
                }
            }
        } catch {
            statusError = "Mic error: \(error.localizedDescription)"
            isListening = false
        }
    }

    private func requestSpeechAuthorization() async -> SFSpeechRecognizerAuthorizationStatus {
        await withCheckedContinuation { cont in
            SFSpeechRecognizer.requestAuthorization { status in
                cont.resume(returning: status)
            }
        }
    }

    private func requestMicPermission() async -> Bool {
        await AVAudioApplication.requestRecordPermission()
    }
}
