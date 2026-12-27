import AVFoundation
import Foundation
import SoyehtVoice
@preconcurrency import Speech

/// Dictation through Apple's Speech framework, on the device when the recognizer supports
/// it. The microphone and speech recognition prompts appear on the first tap of the mic.
@MainActor public final class AppleSpeechRecognizer: SpeechRecognizing {
  private let capture = MicrophoneCapture()
  private let session = RecognitionSession()
  private let requestSpeech: @MainActor () async -> SFSpeechRecognizerAuthorizationStatus
  private let requestMicrophone: @MainActor () async -> DictationAuthorization
  private var request: SFSpeechAudioBufferRecognitionRequest?
  private var task: SFSpeechRecognitionTask?

  public convenience init() {
    self.init(
      requestSpeech: { await SystemCallback.value { SFSpeechRecognizer.requestAuthorization($0) } },
      requestMicrophone: { await MicrophoneCapture.authorization() })
  }

  init(
    requestSpeech: @escaping @MainActor () async -> SFSpeechRecognizerAuthorizationStatus,
    requestMicrophone: @escaping @MainActor () async -> DictationAuthorization
  ) {
    self.requestSpeech = requestSpeech
    self.requestMicrophone = requestMicrophone
  }

  public func authorize() async -> DictationAuthorization {
    let speech = await requestSpeech()
    guard speech == .authorized else { return .denied(.speechRecognition) }
    let microphone = await requestMicrophone()
    guard microphone == .authorized else { return microphone }
    return .authorized
  }

  public func start(
    _ options: SpeechSessionOptions, onEvent: @escaping @MainActor (SpeechEvent) -> Void
  ) throws {
    cancel()
    guard let recognizer = Self.recognizer(for: options.language), recognizer.isAvailable else {
      throw DictationError.unavailable
    }
    let request = SFSpeechAudioBufferRecognitionRequest()
    request.shouldReportPartialResults = true
    if recognizer.supportsOnDeviceRecognition { request.requiresOnDeviceRecognition = true }
    capture.start(Self.feed(request))
    // Every terminal event closes the microphone in one place before notifying the caller.
    let events = session.begin { [weak self] event in
      if case .partial = event {} else { self?.cancel() }
      onEvent(event)
    }
    capture.onEnded = { error in events(.failed(error.localizedDescription)) }
    self.request = request
    task = recognizer.recognitionTask(with: request, resultHandler: Self.report(to: events))
  }

  /// A recognizer for the tag, or for the device's language when there is no tag.
  private static func recognizer(for language: String?) -> SFSpeechRecognizer? {
    if let language { return SFSpeechRecognizer(locale: Locale(identifier: language)) }
    var found: SFSpeechRecognizer?
    _ = systemLocale { locale in
      found = SFSpeechRecognizer(locale: locale)
      return found != nil
    }
    return found
  }

  /// The device locale when Speech accepts it, else without its extensions, else the first of
  /// `preferredLanguages` it accepts. Nothing the person did not list is guessed.
  nonisolated static func systemLocale(
    current: Locale = .current,
    preferredLanguages: [String] = Locale.preferredLanguages,
    hasRecognizer: (Locale) -> Bool
  ) -> Locale? {
    var tried: Set<String> = []
    let candidates =
      [current, Locale(identifier: SpeechVoiceDefault.tag(current.identifier))]
      + preferredLanguages.map { Locale(identifier: SpeechVoiceDefault.tag($0)) }
    for candidate in candidates where tried.insert(candidate.identifier).inserted {
      if hasRecognizer(candidate) { return candidate }
    }
    return nil
  }

  /// The audio tap runs on the audio thread, so it is built outside the main actor.
  nonisolated static func feed(
    _ request: SFSpeechAudioBufferRecognitionRequest
  ) -> MicrophoneCapture.Sink {
    { buffer in request.append(buffer) }
  }

  /// Results arrive on the recognizer's queue and hop to the main actor.
  nonisolated static func report(
    to onEvent: @escaping @MainActor (SpeechEvent) -> Void
  ) -> @Sendable (SFSpeechRecognitionResult?, (any Error)?) -> Void {
    { result, error in
      let text = result?.bestTranscription.formattedString
      let isFinal = result?.isFinal ?? false
      let failure = error?.localizedDescription
      Task { @MainActor in
        for event in SpeechEvent.from(text: text, isFinal: isFinal, failure: failure) {
          onEvent(event)
        }
      }
    }
  }

  public func opened() async -> Bool { await capture.opened() }

  public func finish() {
    capture.stop()
    request?.endAudio()
  }

  public func cancel() {
    session.end()
    capture.stop()
    task?.cancel()
    task = nil
    request = nil
  }
}

enum DictationError: LocalizedError, Equatable {
  case unavailable

  var errorDescription: String? {
    "Speech recognition is not available for this language now."
  }
}

extension DictationEngine {
  /// Apple's Speech framework: no download, every device, the fallback of the catalogue.
  public static let apple = DictationEngine(
    id: "apple", name: "Apple Speech", badge: "Apple",
    summary: "Built in. Works everywhere, on this device when the language allows it.",
    platforms: Set(DictationPlatform.allCases),
    languages: [.system]
      + [
        "pt-BR", "pt-PT", "en-US", "en-GB", "es-ES", "es-MX", "fr-FR", "de-DE", "it-IT",
        "ja-JP", "zh-CN", "zh-TW",
      ].map(DictationLanguage.init(tag:)),
    make: { AppleSpeechRecognizer() })
}
