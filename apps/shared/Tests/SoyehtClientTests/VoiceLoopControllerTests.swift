import Foundation
import Testing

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
