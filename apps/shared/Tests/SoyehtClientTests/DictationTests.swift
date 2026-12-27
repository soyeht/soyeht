import Foundation
import Testing

@testable import SoyehtClient

@MainActor private final class FakeRecognizer: SpeechRecognizing {
  var streamsPartials = true
  var access = DictationAuthorization.authorized
  var authorizations = 0
  var finished = 0
  var cancelled = 0
  var startError: Error?
  private(set) var startedWith: SpeechSessionOptions?
  private(set) var startedCount = 0
  private(set) var emit: (@MainActor (SpeechEvent) -> Void)?

  func authorize() async -> DictationAuthorization {
    authorizations += 1
    return access
  }

  func start(
    _ options: SpeechSessionOptions, onEvent: @escaping @MainActor (SpeechEvent) -> Void
  ) throws {
    if let startError { throw startError }
    startedWith = options
    startedCount += 1
    emit = onEvent
  }

  /// The microphone opens when the test says so.
  var opening = false
  private var openings: [CheckedContinuation<Bool, Never>] = []

  func opened() async -> Bool {
    guard opening else { return true }
    return await withCheckedContinuation { openings.append($0) }
  }

  func microphone(isOpen: Bool) {
    opening = false
    for waiting in openings { waiting.resume(returning: isOpen) }
    openings = []
  }

  func finish() { finished += 1 }
  func cancel() { cancelled += 1 }
}

@MainActor private final class ManualTimers {
  final class Timer: DictationTimer {
    let delay: Duration
    let fire: @MainActor () -> Void
    var cancelled = false
    init(delay: Duration, fire: @escaping @MainActor () -> Void) {
      self.delay = delay
      self.fire = fire
    }
    func cancel() { cancelled = true }
  }

  var timers: [Timer] = []
  var pending: Timer? { timers.last { !$0.cancelled } }

  var scheduler: DictationScheduler {
    { delay, fire in
      let timer = Timer(delay: delay, fire: fire)
      self.timers.append(timer)
      return timer
    }
  }

  func firePending() {
    guard let timer = pending else { return }
    timer.cancelled = true
    timer.fire()
  }
}

@MainActor private func makeController() -> (
  DictationController, FakeRecognizer, ManualTimers, () -> [String]
) {
  let recognizer = FakeRecognizer()
  let timers = ManualTimers()
  let controller = DictationController(
    makeRecognizer: { recognizer }, schedule: timers.scheduler)
  var transcripts: [String] = []
  controller.onTranscript = { transcripts.append($0) }
  return (controller, recognizer, timers, { transcripts })
}

/// Lets the authorization task run.
@MainActor private func settle(_ controller: DictationController) async {
  for _ in 0..<20 where controller.state == .authorizing { await Task.yield() }
}

@MainActor @Test func nothingTouchesTheRecognizerUntilTheFirstTap() {
  var made = 0
  _ = DictationController(makeRecognizer: {
    made += 1
    return FakeRecognizer()
  })
  #expect(made == 0)
}

@MainActor @Test func aSecondTapStopsAndInsertsTheFinalTranscript() async {
  let (controller, recognizer, _, transcripts) = makeController()
  controller.toggle()
  #expect(controller.state == .authorizing)
  await settle(controller)
  #expect(controller.state == .recording(""))
  #expect(controller.isRecording)

  recognizer.emit?(.partial("run the"))
  #expect(controller.state == .recording("run the"))
  controller.toggle()
  #expect(controller.state == .finishing("run the"))
  #expect(recognizer.finished == 1)
  recognizer.emit?(.final("run the tests"))
  #expect(controller.state == .idle)
  #expect(transcripts() == ["run the tests"])
}

@MainActor @Test func theMicShowsThatItListensOnlyOnceTheMicrophoneIsOpen() async throws {
  let (controller, recognizer, timers, _) = makeController()
  recognizer.opening = true
  controller.toggle()
  try await waitUntil { recognizer.emit != nil }
  #expect(controller.state == .authorizing)
  #expect(timers.timers.isEmpty)
  recognizer.microphone(isOpen: true)
  try await waitUntil { controller.state == .recording("") }

  // One the system did not open says why, and never shows that it listens.
  controller.cancel()
  recognizer.opening = true
  controller.toggle()
  try await waitUntil { recognizer.startedCount == 2 }
  recognizer.emit?(.failed("There is no microphone to listen with."))
  recognizer.microphone(isOpen: false)
  await settle(controller)
  #expect(controller.state == .failed("There is no microphone to listen with."))
}

@MainActor @Test func aPressWhileTheMicrophoneOpensGivesTheDictationUp() async throws {
  let (controller, recognizer, timers, transcripts) = makeController()
  recognizer.opening = true
  controller.toggle()
  // The person is being asked for the permission: a press says nothing.
  controller.toggle()
  #expect(controller.state == .authorizing && !controller.isOpeningMicrophone)
  try await waitUntil { controller.isOpeningMicrophone }
  let cancelled = recognizer.cancelled
  controller.toggle()
  #expect(controller.state == .idle && recognizer.cancelled == cancelled + 1)
  // The microphone that opens after that is nobody's.
  recognizer.microphone(isOpen: true)
  for _ in 0..<20 { await Task.yield() }
  #expect(controller.state == .idle && timers.timers.isEmpty && transcripts().isEmpty)
}

@MainActor @Test func silenceAfterSpeechEndsTheDictation() async {
  let (controller, recognizer, timers, transcripts) = makeController()
  controller.toggle()
  await settle(controller)
  #expect(timers.pending?.delay == DictationController.noSpeechTimeout)
  recognizer.emit?(.partial("hello"))
  #expect(timers.pending?.delay == DictationController.silenceTimeout)

  timers.firePending()
  #expect(controller.state == .finishing("hello"))
  #expect(timers.pending?.delay == DictationController.finishTimeout)
  // The recognizer never reports a final result: the last partial is inserted.
  timers.firePending()
  #expect(controller.state == .idle)
  #expect(transcripts() == ["hello"])
}

@MainActor @Test func nothingSaidStopsWithoutInserting() async {
  let (controller, _, timers, transcripts) = makeController()
  controller.toggle()
  await settle(controller)
  timers.firePending()
  timers.firePending()
  #expect(controller.state == .idle)
  #expect(transcripts().isEmpty)
}

@MainActor @Test func aRefusedPermissionExplainsAndTheNextTapAsksAgain() async {
  let (controller, recognizer, _, _) = makeController()
  recognizer.access = .denied(.speechRecognition)
  controller.toggle()
  await settle(controller)
  let reason = "Allow speech recognition for Soyeht in System Settings to dictate."
  #expect(controller.state == .failed(reason))
  #expect(controller.failure == reason)

  recognizer.access = .authorized
  controller.toggle()
  await settle(controller)
  #expect(recognizer.authorizations == 2)
  #expect(controller.isRecording)
}

@MainActor @Test func recognizerErrorsEndInFailed() async {
  let (controller, recognizer, timers, transcripts) = makeController()
  controller.toggle()
  await settle(controller)
  recognizer.emit?(.failed("Audio engine stopped"))
  #expect(controller.state == .failed("Audio engine stopped"))
  #expect(timers.pending == nil)
  #expect(recognizer.cancelled == 1)
  #expect(transcripts().isEmpty)
}

@MainActor @Test func recognizerIsCancelledOnUnsolicitedFinalAndFinishTimeout() async {
  for unsolicited in [true, false] {
    let (controller, recognizer, timers, transcripts) = makeController()
    controller.toggle()
    await settle(controller)
    recognizer.emit?(.partial("hello"))
    if unsolicited {
      recognizer.emit?(.final("hello world"))
      #expect(transcripts() == ["hello world"])
    } else {
      controller.toggle()
      timers.firePending()
      #expect(transcripts() == ["hello"])
    }
    #expect(controller.state == .idle)
    #expect(recognizer.cancelled == 1)
  }
}

@MainActor @Test func failureAfterPartialKeepsTheWordsAlreadyHeard() async {
  let (controller, recognizer, _, transcripts) = makeController()
  controller.toggle()
  await settle(controller)
  recognizer.emit?(.partial("run the tests"))
  recognizer.emit?(.failed("There is no microphone to listen with."))
  #expect(controller.state == .failed("There is no microphone to listen with."))
  #expect(recognizer.cancelled == 1)
  #expect(transcripts() == ["run the tests"])
}

@MainActor @Test func nonStreamingRecognizerSkipsTimersAndCanBeCancelledWhileFinishing() async {
  let (controller, recognizer, timers, transcripts) = makeController()
  recognizer.streamsPartials = false
  controller.toggle()
  await settle(controller)
  #expect(controller.state == .recording(""))
  #expect(timers.pending == nil)

  controller.toggle()
  #expect(controller.state == .finishing(""))
  #expect(recognizer.finished == 1)
  #expect(timers.pending == nil)
  recognizer.emit?(.final("cloud words"))
  #expect(controller.state == .idle)
  #expect(transcripts() == ["cloud words"])

  // Pressing the mic again while waiting cancels the dictation.
  controller.toggle()
  await settle(controller)
  controller.toggle()
  #expect(controller.state == .finishing(""))
  let cancelled = recognizer.cancelled
  controller.toggle()
  #expect(controller.state == .idle && recognizer.cancelled == cancelled + 1)
  // A recognizer-initiated finishing event (e.g. mic ended) also cancels in one press.
  controller.toggle()
  await settle(controller)
  recognizer.emit?(.finishing)
  #expect(controller.state == .finishing("") && !controller.isRecording)
  let before = recognizer.cancelled
  controller.toggle()
  #expect(controller.state == .idle && recognizer.cancelled == before + 1)
}

@Test func appleSystemLocaleOffersCurrentFirstThenStripsExtensionsAndFallsBack() {
  let accepted = Set(["zh_Hans_CN", "zh_Hant_TW", "pt", "en-US", "pt-BR"].map(Locale.init))
  let has: (Locale) -> Bool = { accepted.contains($0) }
  for id in ["zh_Hans_CN", "zh_Hant_TW", "pt"] {
    let locale = Locale(identifier: id)
    let resolved = AppleSpeechRecognizer.systemLocale(
      current: locale, preferredLanguages: [], hasRecognizer: has)
    #expect(resolved == locale)
  }

  let extended = AppleSpeechRecognizer.systemLocale(
    current: Locale(identifier: "en_US@rg=brzzzz"), preferredLanguages: [], hasRecognizer: has)
  #expect(extended == Locale(identifier: "en-US"))

  let fallback = AppleSpeechRecognizer.systemLocale(
    current: Locale(identifier: "en_BR"), preferredLanguages: ["en-BR", "pt-BR"],
    hasRecognizer: has)
  #expect(fallback == Locale(identifier: "pt-BR"))

  // Never guess a language the person did not list.
  let none = AppleSpeechRecognizer.systemLocale(
    current: Locale(identifier: "en_BR"), preferredLanguages: ["en-BR"], hasRecognizer: has)
  #expect(none == nil)
}

@MainActor @Test func appleSpeechAuthorizeDoesNotCheckSystemLocaleAndStartChecksLanguage() async {
  let recognizer = AppleSpeechRecognizer(
    requestSpeech: { .authorized }, requestMicrophone: { .authorized })
  #expect(await recognizer.authorize() == .authorized)
  #expect(throws: DictationError.unavailable) {
    try recognizer.start(SpeechSessionOptions(language: "xx-ZZ")) { _ in }
  }
}

@MainActor @Test func cancelDropsLateEvents() async {
  let (controller, recognizer, _, transcripts) = makeController()
  controller.toggle()
  await settle(controller)
  let late = recognizer.emit
  controller.cancel()
  late?(.final("too late"))
  #expect(controller.state == .idle)
  #expect(recognizer.cancelled == 1)
  #expect(transcripts().isEmpty)
}

@Test func transcriptGoesInAtTheCursorWithOneSpaceAroundIt() {
  #expect(DictationInsertion.insert("tests", into: "", at: nil) == ("tests", 5))
  #expect(DictationInsertion.insert("the tests", into: "Run", at: nil) == ("Run the tests", 13))
  let middle = DictationInsertion.insert("all", into: "Run tests", at: 4)
  #expect(middle.text == "Run all tests")
  #expect(middle.cursor == 7)
  #expect(DictationInsertion.insert("now", into: "Run tests.", at: 9).text == "Run tests now.")
  #expect(DictationInsertion.insert("x", into: "ab", at: 99).text == "ab x")
}
