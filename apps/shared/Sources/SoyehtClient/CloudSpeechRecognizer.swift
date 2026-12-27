import AVFoundation
import Foundation
import SoyehtProtocol

/// The microphone as the cloud recognizer needs it: buffers to a sink until it stops.
@MainActor protocol AudioCapturing: AnyObject {
  func start(_ sink: @escaping MicrophoneCapture.Sink)
  func opened() async -> Bool
  func stop()
  /// The capture ended without `stop()`: the microphone did not open, or the audio it joined went
  /// away and could not be given back.
  var onEnded: (@MainActor (any Error) -> Void)? { get set }
}

extension MicrophoneCapture: AudioCapturing {}

/// Dictation through a cloud provider: the microphone fills a recording, and when the person
/// stops, the whole recording goes to `/audio/transcriptions` and the answer is the final
/// transcript. There are no partial transcripts: the endpoint answers once.
@MainActor final class CloudSpeechRecognizer: SpeechRecognizing {
  /// A recording longer than this is cut: the endpoints refuse files over 25 MB, which is more
  /// than ten minutes of 16 kHz mono audio.
  static let maximumSeconds = ClientPolicy.voiceCloudMaxRecordingSeconds

  var streamsPartials: Bool { false }

  private let requests: CloudSpeechRequests
  private let capture: any AudioCapturing
  private let microphone: @MainActor () async -> DictationAuthorization
  private var recording: Recording?
  private var options = SpeechSessionOptions()
  private var onEvent: (@MainActor (SpeechEvent) -> Void)?
  private var sending: Task<Void, Never>?

  /// Whether the last recording was longer than `maximumSeconds` and so was cut. The caller
  /// reads it once the final transcript arrives, to tell the person.
  private(set) var recordingWasCut = false

  init(
    requests: CloudSpeechRequests, capture: any AudioCapturing = MicrophoneCapture(),
    microphone: @escaping @MainActor () async -> DictationAuthorization = {
      await MicrophoneCapture.authorization()
    }
  ) {
    self.requests = requests
    self.capture = capture
    self.microphone = microphone
  }

  func authorize() async -> DictationAuthorization {
    if let reason = unavailableReason() { return .unavailable(reason) }
    return await microphone()
  }

  func start(
    _ options: SpeechSessionOptions, onEvent: @escaping @MainActor (SpeechEvent) -> Void
  ) throws {
    cancel()
    if let reason = unavailableReason() { throw CloudSpeechError.invalidConfiguration(reason) }
    let recording = Recording(
      limit: WaveAudio.recordingSampleRate * Self.maximumSeconds,
      onLimit: Self.limitReached(of: self))
    let resampler = try AudioResampler(sampleRate: Double(WaveAudio.recordingSampleRate))
    capture.start(Self.sink(resampler, recording))
    capture.onEnded = { [weak self] error in
      guard let self, let recording = self.recording, let onEvent = self.onEvent else { return }
      if !recording.samples.isEmpty {
        self.finishFromCapture()
      } else {
        self.cancel()
        onEvent(.failed(error.localizedDescription))
      }
    }
    self.recording = recording
    self.options = options
    self.onEvent = onEvent
    recordingWasCut = false
  }

  func opened() async -> Bool { await capture.opened() }

  func finish() {
    capture.stop()
    guard let recording, let onEvent else { return }
    self.recording = nil
    self.onEvent = nil
    recordingWasCut = recording.wasCut
    let requests = requests
    let options = options
    sending = Task {
      do {
        if let failure = recording.failure { throw failure }
        let samples = recording.samples
        // Nothing was heard: there is nothing to send to the provider.
        let text =
          samples.isEmpty
          ? ""
          : try await requests.transcribe(
            samples, language: options.language, vocabulary: options.vocabulary)
        if !Task.isCancelled { onEvent(.final(text)) }
      } catch {
        if !Task.isCancelled { onEvent(.failed(error.localizedDescription)) }
      }
    }
  }

  func cancel() {
    capture.stop()
    recording = nil
    onEvent = nil
    sending?.cancel()
    sending = nil
  }

  /// Why the provider cannot be used now: a configuration that is wrong, or a key not saved.
  private func unavailableReason() -> String? {
    do {
      _ = try requests.configuration.credential(in: requests.vault)
      return nil
    } catch {
      return error.localizedDescription
    }
  }

  private func finishAtLimit() {
    guard let recording, recording.wasCut else { return }
    finishFromCapture()
  }

  private func finishFromCapture() {
    guard let onEvent else { return }
    onEvent(.finishing)
    finish()
  }

  /// Built outside the main actor so hitting the limit on the audio thread only hops once.
  nonisolated private static func limitReached(
    of recognizer: CloudSpeechRecognizer
  ) -> @Sendable () -> Void {
    { [weak recognizer] in
      Task { @MainActor [weak recognizer] in recognizer?.finishAtLimit() }
    }
  }

  /// Runs on the audio thread, so it is built outside the main actor.
  nonisolated private static func sink(
    _ resampler: AudioResampler, _ recording: Recording
  ) -> MicrophoneCapture.Sink {
    { buffer in
      do {
        recording.append(try resampler.samples(from: buffer))
      } catch {
        recording.fail(error)
      }
    }
  }

  /// The samples heard so far, appended on the audio thread and read once the person stops.
  final class Recording: @unchecked Sendable {
    private let lock = NSLock()
    private let limit: Int
    private let onLimit: (@Sendable () -> Void)?
    private var heard: [Float] = []
    private var error: (any Error)?
    private var cut = false

    init(limit: Int, onLimit: (@Sendable () -> Void)? = nil) {
      self.limit = limit
      self.onLimit = onLimit
    }

    var samples: [Float] { lock.withLock { heard } }
    var failure: (any Error)? { lock.withLock { error } }
    /// Audio arrived after the limit and was dropped.
    var wasCut: Bool { lock.withLock { cut } }

    func append(_ samples: [Float]) {
      let reached = lock.withLock { () -> Bool in
        let room = max(0, limit - heard.count)
        let first = !cut && samples.count > room
        if first { cut = true }
        heard.append(contentsOf: samples.prefix(room))
        return first
      }
      if reached { onLimit?() }
    }

    func fail(_ failure: any Error) {
      lock.withLock { error = error ?? failure }
    }
  }
}
