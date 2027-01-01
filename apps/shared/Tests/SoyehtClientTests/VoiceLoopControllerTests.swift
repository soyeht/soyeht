import Foundation
import Testing
import os

@testable import SoyehtVoice

@MainActor private func makeLoop(
  voiceDelay: Duration = .zero, options requested: VoiceLoopOptions = VoiceLoopOptions(),
  streamsPartials: Bool = true
) -> (
  controller: VoiceLoopController, audio: FakeAudio, voice: FakeVoice, activity: ScriptedActivity,
  lastRecognizer: () -> LoopFakeRecognizer?
) {
  var options = requested
  if options.firstBuffer == VoiceLoopOptions().firstBuffer {
    options.firstBuffer = VoiceLoopOptions.onFakeAudio.firstBuffer
  }
  let audio = FakeAudio()
  let voice = FakeVoice(delay: voiceDelay)
  let activity = ScriptedActivity()
  var recognizers: [LoopFakeRecognizer] = []
  let controller = VoiceLoopController(
    audio: audio,
    recognizer: {
      let next = LoopFakeRecognizer()
      next.streamsPartials = streamsPartials
      recognizers.append(next)
      return next
    }, synthesizer: voice, activity: activity, options: options)
  return (controller, audio, voice, activity, { recognizers.last })
}

@MainActor private func hear(
  _ frames: Int, level: Double, on controller: VoiceLoopController, activity: ScriptedActivity
) async {
  activity.level = level
  await controller.feed([Float](repeating: 0, count: frames * VoiceFrames.size))
}

@MainActor @Test func loopCancelsRecognizerOnFinalAndFailed() async throws {
  for fail in [false, true] {
    let (controller, _, _, activity, lastRecognizer) = makeLoop()
    try await controller.start()
    await hear(3, level: 0.9, on: controller, activity: activity)
    let first = try #require(lastRecognizer())
    if fail {
      first.onEvent?(.failed("stopped"))
    } else {
      await hear(11, level: 0.1, on: controller, activity: activity)
      try await waitUntil { controller.phase == .finalizing }
      first.onEvent?(.final("hello"))
    }
    #expect(first.cancelled)
    controller.stop()
  }
}

/// A loop that speaks the first sentence of a reply that goes on.
@MainActor private func speakingFirstSentence() async throws -> (
  VoiceLoopController, FakeAudio
) {
  let (controller, audio, _, _, _) = makeLoop()
  try controller.startSpeaking()
  controller.replyUpdated("The first sentence is long enough. Still going", final: false, id: "m1")
  try await waitUntil { audio.played.count == 1 }
  return (controller, audio)
}

@MainActor @Test func abortedMidStreamReplyDoesNotLeaveLoopStuck() async throws {
  let (controller, audio) = try await speakingFirstSentence()
  audio.finishPlayback()
  controller.replyEnded()
  try await waitUntil { controller.phase == .waiting }
  controller.stop()
}

@MainActor @Test func replyEndedWithoutFinishPendingKeepsStreamingReplyAlive() async throws {
  let (controller, audio) = try await speakingFirstSentence()
  controller.replyEnded(turnEnded: true, finishPending: false)
  audio.finishPlayback()
  try await Task.sleep(for: .milliseconds(30))
  #expect(controller.phase == .playing)
  controller.replyUpdated(
    "The first sentence is long enough. Still going now.", final: true, id: "m1")
  try await waitUntil { audio.played.count == 2 }
  audio.finishPlayback()
  try await waitUntil { controller.phase == .waiting }
  controller.stop()
}

@MainActor @Test func changingVoiceMidReplySpeaksNextSentenceWithNewVoiceWithoutLosingReply()
  async throws
{
  let (controller, audio, firstVoice, _, _) = makeLoop()
  let secondVoice = FakeVoice()
  try controller.startSpeaking()
  controller.replyUpdated(
    "The first sentence is long enough. The second sentence is too.", final: true, id: "m1")
  try await waitUntil { audio.played.count == 1 }
  #expect(await firstVoice.spoken.first == "The first sentence is long enough.")

  controller.reconfigure(
    recognizer: { LoopFakeRecognizer() }, language: "pt-BR", vocabulary: [],
    synthesizer: secondVoice, voice: SpeechSynthesisOptions(voice: "v2"))
  audio.finishPlayback()
  try await waitUntil { audio.played.count == 2 }
  audio.finishPlayback()
  try await waitUntil { controller.phase == .waiting }
  #expect(await secondVoice.spoken == ["The second sentence is too."])
  controller.stop()
}

@MainActor @Test func interruptWhileFirstSentenceSynthesizesStopsSpeechWithoutCancellingTurn()
  async throws
{
  let (controller, audio, _, _, _) = makeLoop(voiceDelay: .seconds(5))
  var cancelled = 0
  controller.onCancelReply = { cancelled += 1 }
  try controller.startSpeaking()
  controller.replyUpdated("Hello there, friend.", final: false, id: "m1")
  await Task.yield()
  #expect(controller.phase == .waiting)
  controller.interrupt()
  #expect(cancelled == 0)
  // Late chunks of the silenced reply are dropped too.
  controller.replyUpdated("Hello there, friend. More words.", final: true, id: "m1")
  try await Task.sleep(for: .milliseconds(50))
  #expect(audio.played.isEmpty)
  controller.stop()
}

@MainActor @Test func finalizeTimeoutReportsFailureOnlyWithPartialAndClearsWhenVoiceMovesOn()
  async throws
{
  var options = VoiceLoopOptions()
  options.turn.finalizeTimeoutMs = 300
  let (controller, audio, _, activity, lastRecognizer) = makeLoop(options: options)
  try await controller.start()

  // Background noise with no partial text never triggers the timeout failure.
  await hear(3, level: 0.9, on: controller, activity: activity)
  await hear(11, level: 0.1, on: controller, activity: activity)
  try await waitUntil { controller.phase == .finalizing }
  await hear(12, level: 0.1, on: controller, activity: activity)
  #expect(controller.phase == .waiting && controller.failure == nil)

  // Words heard before timeout report the failure, and a spoken reply clears it.
  await hear(3, level: 0.9, on: controller, activity: activity)
  lastRecognizer()?.onEvent?(.partial("hello"))
  await hear(11, level: 0.1, on: controller, activity: activity)
  try await waitUntil { controller.phase == .finalizing }
  await hear(12, level: 0.1, on: controller, activity: activity)
  #expect(controller.phase == .waitingReply)
  #expect(controller.failure == "The speech recognizer did not answer in time.")

  controller.replyUpdated("Answer.", final: true, id: "m1")
  try await waitUntil { audio.played.count == 1 }
  #expect(controller.failure == nil)
  audio.finishPlayback()
  try await waitUntil { controller.phase == .waiting }

  // Hearing the next turn also clears the timeout failure.
  await hear(3, level: 0.9, on: controller, activity: activity)
  lastRecognizer()?.onEvent?(.partial("again"))
  await hear(11, level: 0.1, on: controller, activity: activity)
  try await waitUntil { controller.phase == .finalizing }
  await hear(12, level: 0.1, on: controller, activity: activity)
  #expect(controller.failure == "The speech recognizer did not answer in time.")
  controller.replyEnded()
  await hear(3, level: 0.9, on: controller, activity: activity)
  #expect(controller.failure == nil)
  controller.stop()
}

@MainActor @Test func nonStreamingRecognizerWaitsPastFinalizeTimeoutCanInterruptAndReportsFailure()
  async throws
{
  var options = VoiceLoopOptions()
  options.turn.finalizeTimeoutMs = 300
  let (controller, _, _, activity, lastRecognizer) = makeLoop(
    options: options, streamsPartials: false)
  var turns: [VoiceTurn] = []
  controller.onTurn = { turns.append($0) }
  try await controller.start()

  // Waits past finalizeTimeoutMs and delivers the turn when the cloud answer arrives.
  await hear(3, level: 0.9, on: controller, activity: activity)
  await hear(11, level: 0.1, on: controller, activity: activity)
  try await waitUntil { controller.phase == .finalizing }
  await hear(20, level: 0.1, on: controller, activity: activity)
  #expect(controller.phase == .finalizing && lastRecognizer()?.cancelled == false)
  lastRecognizer()?.onEvent?(.final("cloud answer"))
  #expect(turns == [VoiceTurn(text: "cloud answer")])
  controller.replyEnded()

  // The person can interrupt while waiting for the cloud answer.
  await hear(3, level: 0.9, on: controller, activity: activity)
  await hear(11, level: 0.1, on: controller, activity: activity)
  try await waitUntil { controller.phase == .finalizing }
  let pending = try #require(lastRecognizer())
  controller.interrupt()
  #expect(controller.phase == .waiting && pending.cancelled)

  // A failure from the cloud recognizer is reported like any other.
  await hear(3, level: 0.9, on: controller, activity: activity)
  await hear(11, level: 0.1, on: controller, activity: activity)
  try await waitUntil { controller.phase == .finalizing }
  lastRecognizer()?.onEvent?(.failed("The provider did not answer in time."))
  #expect(controller.phase == .waiting)
  #expect(controller.failure == "The provider did not answer in time.")
  controller.stop()
}

private actor ScriptedVoice: SpeechSynthesizing {
  private(set) var spoken: [String] = []
  private var failAll: Bool
  private var failOn: Set<String>

  init(failAll: Bool = false, failOn: Set<String> = []) {
    self.failAll = failAll
    self.failOn = failOn
  }

  func setFailAll(_ value: Bool) { failAll = value }

  func synthesize(_ text: String, options: SpeechSynthesisOptions) async throws -> SynthesizedSpeech
  {
    spoken.append(text)
    if failAll || failOn.contains(text) { throw VoiceModelError.prediction("scripted") }
    return SynthesizedSpeech(samples: [Float](repeating: 0.2, count: 1600), sampleRate: 16_000)
  }
}

@MainActor @Test func twoSynthesisFailuresDropReplyAndNextReplyRecovers() async throws {
  let audio = FakeAudio()
  let voice = ScriptedVoice(failAll: true)
  let activity = ScriptedActivity()
  var recognizer: LoopFakeRecognizer?
  let controller = VoiceLoopController(
    audio: audio,
    recognizer: {
      let next = LoopFakeRecognizer()
      recognizer = next
      return next
    }, synthesizer: voice, activity: activity, options: .onFakeAudio)
  var cancelled = 0
  controller.onCancelReply = { cancelled += 1 }
  try await controller.start()
  await hear(3, level: 0.9, on: controller, activity: activity)
  await hear(11, level: 0.1, on: controller, activity: activity)
  try await waitUntil { controller.phase == .finalizing }
  recognizer?.onEvent?(.final("hello"))
  #expect(controller.phase == .waitingReply)

  let text = "First sentence fails here. Second sentence fails here. Third never tried."
  controller.replyUpdated(text, final: false, id: "m1")
  try await waitUntil { controller.phase == .waiting }
  #expect(await voice.spoken == ["First sentence fails here.", "Second sentence fails here."])
  #expect(controller.failure != nil && cancelled == 0)
  // Late growth of the same dropped message is ignored.
  controller.replyUpdated(text + " Fourth late.", final: true, id: "m1")
  try await Task.sleep(for: .milliseconds(30))
  #expect(await voice.spoken.count == 2)
  // The next reply is tried again from zero.
  await voice.setFailAll(false)
  controller.replyUpdated("Next reply works fine.", final: true, id: "m2")
  try await waitUntil { audio.played.count == 1 }
  audio.finishPlayback()
  try await waitUntil { controller.phase == .waiting }
  controller.stop()
}

@MainActor @Test func oneSynthesisFailureInTheMiddleStillSpeaksTheNext() async throws {
  let audio = FakeAudio()
  let voice = ScriptedVoice(failOn: ["Middle fails here."])
  let controller = VoiceLoopController(
    audio: audio, recognizer: { LoopFakeRecognizer() }, synthesizer: voice,
    activity: ScriptedActivity(), options: .onFakeAudio)
  try controller.startSpeaking()
  controller.replyUpdated(
    "First plays fine. Middle fails here. Last plays fine.", final: true, id: "m1")
  try await waitUntil { audio.played.count == 1 }
  audio.finishPlayback()
  try await waitUntil { audio.played.count == 2 }
  audio.finishPlayback()
  try await waitUntil { controller.phase == .waiting }
  #expect(controller.failure != nil)
  #expect(await voice.spoken.count == 3)
  controller.stop()
}

@MainActor @Test func stopCancelsPendingReplyAndClearsTranscriptAndInputLevel() async throws {
  let (controller, audio, _, activity, lastRecognizer) = makeLoop()
  try await controller.start()
  activity.level = 0.9
  await controller.feed([Float](repeating: 0.5, count: 3 * VoiceFrames.size))
  lastRecognizer()?.onEvent?(.partial("draft"))
  #expect(controller.partialTranscript == "draft" && controller.inputLevel > 0)
  controller.replyUpdated("The first sentence is long enough. Still going", final: false, id: "m1")
  controller.interrupt()
  try await waitUntil { audio.played.count == 1 }

  controller.stop()
  #expect(controller.partialTranscript.isEmpty && controller.inputLevel == 0)

  try controller.startSpeaking()
  controller.replyUpdated("Next reply is whole.", final: true, id: "m2")
  try await waitUntil { audio.played.count == 2 }
  audio.finishPlayback()
  try await waitUntil { controller.phase == .waiting && audio.played.count == 2 }
  controller.stop()
}

@MainActor @Test func nonStreamingProbeWaitsPastProbeAndFinalizeTimeouts() async throws {
  var options = VoiceLoopOptions()
  options.turn.probeTimeoutMs = 200
  options.turn.finalizeTimeoutMs = 200
  let (controller, audio, _, activity, lastRecognizer) = makeLoop(
    options: options, streamsPartials: false)
  var turn: VoiceTurn?
  controller.onTurn = { turn = $0 }
  try await controller.start()

  controller.replyUpdated("Hi there, friend. Still going", final: false, id: "m1")
  try await waitUntil { audio.played.count == 1 }

  await hear(11, level: 0.9, on: controller, activity: activity)
  #expect(controller.phase == .probing)
  await hear(11, level: 0.1, on: controller, activity: activity)
  #expect(lastRecognizer()?.finished == true)
  // Frames well past probeTimeoutMs + finalizeTimeoutMs do not drop a finishing probe.
  await hear(30, level: 0.1, on: controller, activity: activity)
  #expect(controller.phase == .probing && lastRecognizer()?.cancelled == false)

  lastRecognizer()?.onEvent?(.final("wait stop"))
  #expect(controller.phase == .hearing && audio.stoppedPlayback == 1)
  await hear(11, level: 0.1, on: controller, activity: activity)
  try await waitUntil { turn != nil }
  #expect(turn?.text == "wait stop" && turn?.heardOfInterruptedReply != nil)
  controller.stop()
}

private final class BlockingActivity: VoiceActivityDetecting, @unchecked Sendable {
  private let enteredFlag = OSAllocatedUnfairLock(initialState: false)
  let release = DispatchSemaphore(value: 0)
  private var blocked = false

  var hasEntered: Bool { enteredFlag.withLock { $0 } }

  func probability(of frame: [Float]) throws -> Double {
    if !blocked {
      blocked = true
      enteredFlag.withLock { $0 = true }
      release.wait()
    }
    return 0.9
  }

  func reset() {}
}

@MainActor @Test func recognizerFailureIsKeptAndStopsRestartingOnRepeat() async throws {
  let (controller, audio, _, activity, lastRecognizer) = makeLoop()
  var turns: [VoiceTurn] = []
  controller.onTurn = { turns.append($0) }
  try await controller.start()

  await hear(3, level: 0.9, on: controller, activity: activity)
  let first = try #require(lastRecognizer())
  first.onEvent?(.partial("first"))
  first.onEvent?(.failed("first error"))
  #expect(controller.failure == "first error")
  let second = try #require(lastRecognizer())
  #expect(second !== first)
  second.onEvent?(.partial("second"))
  second.onEvent?(.failed("second error"))
  #expect(controller.failure == "second error")
  #expect(lastRecognizer() === second)
  await hear(11, level: 0.1, on: controller, activity: activity)
  try await waitUntil { turns.count == 1 }
  #expect(turns == [VoiceTurn(text: "first second")])
  #expect(controller.failure == "second error")

  // A failure during a probe after a maybe-echo partial keeps its failure reason.
  controller.replyUpdated("Stop now, please.", final: true, id: "m1")
  try await waitUntil { audio.played.count == 1 }
  await hear(11, level: 0.9, on: controller, activity: activity)
  #expect(controller.phase == .probing)
  let probe = try #require(lastRecognizer())
  probe.onEvent?(.partial("stop"))
  #expect(controller.phase == .probing)
  probe.onEvent?(.failed("probe error"))
  #expect(controller.phase == .hearing)
  #expect(controller.failure == "probe error")
  controller.stop()
}

@MainActor @Test func staleFramesFromFrontEndDoNotLeakIntoSpeakOnlySession() async throws {
  let audio = FakeAudio()
  let activity = BlockingActivity()
  let controller = VoiceLoopController(
    audio: audio, recognizer: { LoopFakeRecognizer() }, synthesizer: FakeVoice(),
    activity: activity, options: .onFakeAudio)
  try await controller.start()
  let feeding = Task {
    await controller.feed([Float](repeating: 0.5, count: 3 * VoiceFrames.size))
  }
  try await waitUntil { activity.hasEntered }
  controller.stop()
  try controller.startSpeaking()
  activity.release.signal()
  await feeding.value
  #expect(controller.phase == .waiting)
  #expect(controller.inputLevel == 0 && controller.now == 0 && audio.replays.isEmpty)
  controller.stop()
}

@MainActor @Test func partialTranscriptKeepsCarriedWordsAfterMidTurnRestart() async throws {
  let (controller, _, _, activity, lastRecognizer) = makeLoop()
  try await controller.start()
  var turns: [VoiceTurn] = []
  controller.onTurn = { turns.append($0) }
  await hear(3, level: 0.9, on: controller, activity: activity)
  let first = try #require(lastRecognizer())
  first.onEvent?(.final("first part"))
  #expect(controller.partialTranscript == "first part")
  let second = try #require(lastRecognizer())
  #expect(second !== first)
  second.onEvent?(.partial("second"))
  #expect(controller.partialTranscript == "first part second")
  await hear(11, level: 0.1, on: controller, activity: activity)
  try await waitUntil { controller.phase == .finalizing }
  second.onEvent?(.final("second part"))
  #expect(controller.partialTranscript == "first part second part")
  #expect(turns == [VoiceTurn(text: "first part second part")])
  controller.stop()
}

@MainActor @Test(arguments: [false, true])
func timeTheComputerStoodStillIsNotTheMicrophonesSilence(arrived: Bool) {
  let stamp = VoiceLoopController.AudioStamp()
  if arrived { stamp.mark() }
  let woke = SuspendingClock.now.advanced(by: .seconds(60))
  #expect(stamp.silence(at: woke).duration >= .seconds(59))
  stamp.countAgain(from: woke)
  let next = stamp.silence(at: woke.advanced(by: .seconds(1)))
  #expect(next.duration == .seconds(1) && next.arrived == arrived)
}
