import Foundation
import Observation
import SoyehtProtocol
import Testing

@testable import SoyehtClient
@testable import SoyehtVoice

@MainActor @Observable private final class SessionHost: AvatarPaneHost {
  var messages: [TranscriptMessage] = []
  var active: String?
  var epoch = AvatarReadEpoch()
  var settings: AvatarVoiceSettings?
  @ObservationIgnored var refreshes = 0
  @ObservationIgnored var refreshLands = true
  @ObservationIgnored var holdRefreshes = false
  @ObservationIgnored var held: [CheckedContinuation<Void, Never>] = []
  @ObservationIgnored var onRefresh: (@MainActor () -> Void)?
  @ObservationIgnored var refusal: (any Error)?
  @ObservationIgnored var cancels = 0
  @ObservationIgnored var submits = 0

  func transcript(of paneId: String) -> [TranscriptMessage] { messages }
  func activePrompt(of paneId: String) -> String? { active }
  func readEpoch(of paneId: String) -> AvatarReadEpoch { epoch }
  func voiceSettings(for paneId: String) -> AvatarVoiceSettings? { settings }
  func refresh(_ paneId: String) async -> Bool {
    refreshes += 1
    if holdRefreshes { await withCheckedContinuation { held.append($0) } }
    onRefresh?()
    return refreshLands
  }
  func submit(_ text: String, to paneId: String) async throws -> String? {
    if let refusal { throw refusal }
    submits += 1
    return "p\(submits)"
  }
  func removeQueued(_ promptId: String, in paneId: String) async -> Bool { true }
  func cancelTurn(in paneId: String) { cancels += 1 }
  func follow(_ paneId: String, viewer: AgentPaneViewer, _ following: Bool) {}
}

@MainActor private final class SessionRig {
  let host = SessionHost()
  let audio = FakeAudio()
  let voice: FakeVoice
  let activity = ScriptedActivity()
  var recognizers: [LoopFakeRecognizer] = []
  var loop: VoiceLoopController?
  var updates = 0
  private(set) var session: AvatarPaneSession!

  init(
    key: String, speakReplies: Bool = false, voiceDelay: Duration = .zero,
    settings: AvatarVoiceSettings? = nil, options: VoiceLoopOptions = .onFakeAudio
  ) {
    voice = FakeVoice(delay: voiceDelay)
    host.settings = settings
    let defaults = scratchDefaults(key)
    defaults.set(speakReplies, forKey: "soyeht.avatar.speak.w")
    session = AvatarPaneSession(
      paneId: "p", workspaceId: "w", avatarId: "a1", host: host, stage: nil, preferences: defaults,
      makeLoop: { [weak self] in
        guard let self else { fatalError("rig gone") }
        let made = VoiceLoopController(
          audio: self.audio,
          recognizer: {
            let next = LoopFakeRecognizer()
            self.recognizers.append(next)
            return next
          }, synthesizer: self.voice, activity: self.activity, options: options)
        self.loop = made
        return made
      },
      updateLoop: { [weak self] _ in self?.updates += 1 })
  }
}

@MainActor @Test func midStreamReplayFinishesPendingReplyAndDoesNotRepeatIt() async throws {
  let rig = SessionRig(key: "replay-fix", speakReplies: true)
  rig.session.setStageShown(true)
  try await waitUntil { rig.audio.playbackOnlyCount == 1 }

  rig.host.active = "p1"
  rig.host.messages = [
    transcriptMessage("m1", "The first sentence is long enough. Still going", complete: false)
  ]
  try await waitUntil { rig.audio.played.count == 1 }
  rig.audio.finishPlayback()

  // Session replays with a new id for the same message: pending m1 is finalized and not repeated.
  rig.host.messages = [
    transcriptMessage("m10", "The first sentence is long enough. Still going", complete: false)
  ]
  rig.host.active = nil
  rig.host.epoch.replays += 1
  try await waitUntil { rig.session.state == .idle }
  #expect(await rig.voice.spoken == ["The first sentence is long enough."])

  rig.host.messages.append(transcriptMessage("m11", "A fresh reply arrives now.", complete: true))
  try await waitUntil { rig.audio.played.count == 2 }
  #expect(
    await rig.voice.spoken == ["The first sentence is long enough.", "A fresh reply arrives now."])
  rig.session.close()
}

@MainActor @Test func midTurnReplayKeepsWaitingReplyWhileAgentStillWorks() async throws {
  let rig = SessionRig(key: "replay-waiting")
  rig.session.toggleVoice()
  try await waitUntil { rig.audio.startCount == 1 }
  let loop = try #require(rig.loop)

  // Speak a turn; loop enters waitingReply while the agent works on p1.
  rig.activity.level = 0.9
  await loop.feed([Float](repeating: 0, count: 3 * VoiceFrames.size))
  rig.activity.level = 0.1
  await loop.feed([Float](repeating: 0, count: 11 * VoiceFrames.size))
  try await waitUntil { loop.phase == .finalizing }
  rig.recognizers.last?.onEvent?(.final("hello"))
  rig.host.active = "p1"
  try await waitUntil { loop.phase == .waitingReply }

  // A session replay occurs while p1 is still running: loop stays in waitingReply.
  rig.host.epoch.replays += 1
  try await waitUntil { rig.host.refreshes >= 2 }
  try await Task.sleep(for: .milliseconds(30))
  #expect(loop.phase == .waitingReply)
  rig.session.close()
}

@MainActor @Test func failedSubmitDoesNotMarkStreamingReplyFinal() async throws {
  struct Refused: LocalizedError {
    var errorDescription: String? { "Refused." }
  }
  let rig = SessionRig(key: "failed-submit", speakReplies: true)
  rig.host.refusal = Refused()
  rig.session.setStageShown(true)
  try await waitUntil { rig.audio.playbackOnlyCount == 1 }
  let loop = try #require(rig.loop)

  rig.host.active = "p1"
  rig.host.messages = [
    transcriptMessage("m1", "The first sentence is long enough. Still going", complete: false)
  ]
  try await waitUntil { rig.audio.played.count == 1 }

  loop.onTurn?(VoiceTurn(text: "second"))
  try await waitUntil { rig.session.notice == "Refused." }
  rig.audio.finishPlayback()
  try await Task.sleep(for: .milliseconds(30))
  #expect(loop.phase == .playing)
  rig.session.close()
}

@MainActor @Test func settingsChangesUpdateRunningLoopAndTransientNilIsIgnored() async throws {
  let v1 = AvatarVoiceSettings(
    hearing: AvatarHearing(providerId: "apple", language: "en-US"),
    voice: AvatarVoice(providerId: "apple", voiceId: "v1"))
  let v2 = AvatarVoiceSettings(
    hearing: AvatarHearing(providerId: "apple", language: "pt-BR"),
    voice: AvatarVoice(providerId: "apple", voiceId: "v2"))
  let v3 = AvatarVoiceSettings(
    hearing: AvatarHearing(providerId: "apple", language: "es-ES"),
    voice: AvatarVoice(providerId: "apple", voiceId: "v3"))
  let rig = SessionRig(key: "settings-fix", speakReplies: true, settings: v1)
  rig.session.setStageShown(true)
  try await waitUntil { rig.audio.playbackOnlyCount == 1 }

  rig.host.settings = v2
  try await waitUntil { rig.updates == 1 }

  // Reconnect clears settings to nil, then restores v2: neither triggers an update.
  rig.host.settings = nil
  try await Task.sleep(for: .milliseconds(30))
  rig.host.settings = v2
  try await Task.sleep(for: .milliseconds(30))
  #expect(rig.updates == 1)

  // Real change after reconnect updates the loop.
  rig.host.settings = v3
  try await waitUntil { rig.updates == 2 }
  #expect(rig.audio.playbackOnlyCount == 1)
  rig.session.close()
}

@MainActor @Test func failedInitialRefreshDoesNotSwallowNewTurnReplyWhenRetryLands() async throws {
  let rig = SessionRig(key: "refresh-fix")
  rig.host.refreshLands = false
  rig.session.toggleVoice()
  try await waitUntil { rig.audio.startCount == 1 }
  #expect(rig.session.voiceStartPending)

  // Engine recovers and the agent replies to a new turn started after voice began.
  rig.host.refreshLands = true
  rig.host.messages = [
    TranscriptMessage(
      localId: "m0", generation: 1, seq: "1", role: .assistant, kind: .message,
      text: "Old history.", complete: true, promptId: "p0"),
    TranscriptMessage(
      localId: "m1", generation: 1, seq: "2", role: .assistant, kind: .message,
      text: "New answer.", complete: true, promptId: "p1"),
  ]
  rig.host.active = "p1"
  try await waitUntil { rig.audio.played.count == 1 }
  #expect(await rig.voice.spoken == ["New answer."])
  rig.session.close()
}

@MainActor @Test func promptStartingDuringInitialRefreshIsSpokenAndPreExistingTurnIsHistory()
  async throws
{
  // A prompt starting while the initial refresh is still in flight (before ranOnce) is spoken.
  let fresh = SessionRig(key: "prompt-during-refresh")
  fresh.host.holdRefreshes = true
  fresh.session.toggleVoice()
  try await waitUntil { fresh.host.held.count == 1 }
  fresh.host.active = "p1"
  try await Task.sleep(for: .milliseconds(20))
  fresh.host.messages = [
    TranscriptMessage(
      localId: "m1", generation: 1, seq: "1", role: .assistant, kind: .message,
      text: "Fresh reply.", complete: true, promptId: "p1")
  ]
  fresh.host.held[0].resume()
  try await waitUntil { fresh.audio.played.count == 1 }
  #expect(await fresh.voice.spoken == ["Fresh reply."])
  fresh.session.close()

  // A turn already running on the engine before the pane loaded is history, not read aloud.
  let loaded = SessionRig(key: "preexisting-turn")
  loaded.host.onRefresh = { [weak host = loaded.host] in
    host?.active = "p0"
    host?.messages = [
      TranscriptMessage(
        localId: "m0", generation: 1, seq: "1", role: .assistant, kind: .message,
        text: "Earlier turn.", complete: true, promptId: "p0")
    ]
  }
  loaded.session.toggleVoice()
  try await waitUntil { loaded.audio.startCount == 1 }
  try await Task.sleep(for: .milliseconds(50))
  #expect(loaded.audio.played.isEmpty)
  loaded.session.close()
}

@MainActor @Test func interruptWhileSynthesizingDoesNotCancelNewActiveTurn() async throws {
  let rig = SessionRig(key: "interrupt-synth", speakReplies: true, voiceDelay: .seconds(5))
  rig.session.setStageShown(true)
  try await waitUntil { rig.audio.playbackOnlyCount == 1 }

  rig.host.messages = [transcriptMessage("m1", "Delayed voice.", complete: true)]
  try await Task.sleep(for: .milliseconds(30))
  rig.host.active = "p2"
  try await Task.sleep(for: .milliseconds(30))

  rig.session.interrupt()
  try await Task.sleep(for: .milliseconds(50))
  #expect(rig.host.cancels == 0 && rig.audio.played.isEmpty)
  rig.session.close()
}

@MainActor @Test func typedTurnClearsRecognizerTimeoutNotice() async throws {
  var options = VoiceLoopOptions.onFakeAudio
  options.turn.finalizeTimeoutMs = 300
  let rig = SessionRig(key: "timeout-clear", options: options)
  rig.session.toggleVoice()
  try await waitUntil { rig.audio.startCount == 1 }
  let loop = try #require(rig.loop)

  rig.activity.level = 0.9
  await loop.feed([Float](repeating: 0, count: 3 * VoiceFrames.size))
  rig.recognizers.last?.onEvent?(.partial("hello"))
  rig.activity.level = 0.1
  await loop.feed([Float](repeating: 0, count: 11 * VoiceFrames.size))
  try await waitUntil { loop.phase == .finalizing }
  await loop.feed([Float](repeating: 0, count: 12 * VoiceFrames.size))
  try await waitUntil { rig.session.notice == "The speech recognizer did not answer in time." }

  // End the first turn without a spoken reply, then start a typed turn.
  loop.replyEnded()
  try await waitUntil { loop.phase == .waiting }
  rig.host.active = "p2"
  try await waitUntil { rig.session.notice == nil }
  rig.session.close()
}

/// An audio fake that holds `play` before `started` is invoked, to test stopping while opening.
@MainActor private final class HeldStartAudio: VoiceAudio {
  var onFailure: (@MainActor (String) -> Void)?
  var foreignCaptureActive = false
  var foreignLeftAt = 0
  var playbackPosition: Double = 0
  var stoppedPlayback = 0
  var playedCount = 0
  var holdingStart: Bool { startGate != nil }
  private var startGate: CheckedContinuation<Bool, Never>?

  func start(onSamples: @escaping @Sendable ([Float]) -> Void) async throws {}
  func startPlayback() throws {}
  func stop() { stopPlayback() }
  func listening(from milliseconds: Int, _ start: () throws -> Void) rethrows { try start() }

  func play(_ speech: SynthesizedSpeech, started: @escaping @MainActor () -> Void) async throws {
    let proceed = await withCheckedContinuation { startGate = $0 }
    if proceed {
      playedCount += 1
      started()
    }
  }

  func stopPlayback() {
    stoppedPlayback += 1
    let gate = startGate
    startGate = nil
    gate?.resume(returning: false)
  }

  func releaseStart() {
    let gate = startGate
    startGate = nil
    gate?.resume(returning: true)
  }
}

@MainActor private func speakTurn(
  on loop: VoiceLoopController, activity: ScriptedActivity,
  recognizers: @MainActor () -> [LoopFakeRecognizer], words: String
) async throws {
  activity.level = 0.9
  await loop.feed([Float](repeating: 0, count: 3 * VoiceFrames.size))
  activity.level = 0.1
  await loop.feed([Float](repeating: 0, count: 11 * VoiceFrames.size))
  try await waitUntil { loop.phase == .finalizing }
  recognizers().last?.onEvent?(.final(words))
}

@MainActor @Test func failedSubmitNoticeStaysAcrossLooksUntilDismissedOrNextTurnTakenOrVoiceEnds()
  async throws
{
  struct Refused: LocalizedError {
    var errorDescription: String? { "Refused." }
  }
  let rig = SessionRig(key: "submit-notice-stays")
  rig.host.refusal = Refused()
  rig.session.toggleVoice()
  try await waitUntil { rig.audio.startCount == 1 }
  let loop = try #require(rig.loop)

  // A real voice turn enters waitingReply, then submit fails and replyEnded triggers take().
  try await speakTurn(
    on: loop, activity: rig.activity, recognizers: { rig.recognizers }, words: "hello")
  try await waitUntil { loop.phase == .waiting && rig.session.notice == "Refused." }

  // Another look does not wipe the notice.
  rig.host.settings = AvatarVoiceSettings(
    hearing: AvatarHearing(providerId: "apple", language: "en-US"))
  try await waitUntil { rig.session.notice == "Refused." }

  // Closing it clears the notice.
  rig.session.dismissNotice()
  #expect(rig.session.notice == nil)

  // A later turn taken by the engine clears a new notice.
  try await speakTurn(
    on: loop, activity: rig.activity, recognizers: { rig.recognizers }, words: "again")
  try await waitUntil { loop.phase == .waiting && rig.session.notice == "Refused." }
  rig.host.refusal = nil
  try await rig.session.submit("taken").value
  #expect(rig.session.notice == nil)

  // A conversation that ends by itself says why, and not what was refused before.
  rig.host.refusal = Refused()
  try await speakTurn(
    on: loop, activity: rig.activity, recognizers: { rig.recognizers }, words: "third")
  try await waitUntil { loop.phase == .waiting && rig.session.notice == "Refused." }
  rig.audio.onFailure?("The audio device was removed.")
  try await waitUntil { rig.session.notice == "The audio device was removed." }
  rig.session.close()
}

@MainActor @Test(arguments: [false, true])
func interruptWhileStartingFirstSentenceNeverPlaysIt(probing: Bool) async throws {
  let audio = HeldStartAudio()
  let activity = ScriptedActivity()
  var recognizers: [LoopFakeRecognizer] = []
  let loop = VoiceLoopController(
    audio: audio,
    recognizer: {
      let next = LoopFakeRecognizer()
      recognizers.append(next)
      return next
    }, synthesizer: FakeVoice(), activity: activity, options: .onFakeAudio)
  try await loop.start()
  try await speakTurn(on: loop, activity: activity, recognizers: { recognizers }, words: "hello")
  try await waitUntil { loop.phase == .waitingReply }
  loop.replyUpdated("First sentence.", final: true, id: "m1")
  try await waitUntil { audio.holdingStart }
  if probing {
    let turn = VoiceLoopOptions.onFakeAudio.turn
    let frames = turn.bargeInMs / turn.frameMs + 2
    activity.level = 0.9
    await loop.feed([Float](repeating: 0, count: frames * VoiceFrames.size))
    try await waitUntil { loop.phase == .probingWait }
  }
  loop.interrupt()
  audio.releaseStart()
  try await waitUntil { !audio.holdingStart }
  #expect(audio.playedCount == 0)
  #expect(audio.stoppedPlayback > 0)
  #expect(loop.phase == .waiting)
  loop.stop()
}

@MainActor @Test func replyToPromptAfterVoiceOnIsReadDuringCurrentRefreshAndAfterReconnect()
  async throws
{
  let rig = SessionRig(key: "catchup-prompts")
  rig.host.messages = [
    TranscriptMessage(
      localId: "m0", generation: 1, seq: "1", role: .assistant, kind: .message,
      text: "Before voice.", complete: true, promptId: "p0")
  ]
  rig.session.onReply = { _ in }
  try await waitUntil { rig.host.refreshes == 1 }

  // (a) Pane is current; a reply arriving during the voice-start refresh is spoken.
  rig.host.holdRefreshes = true
  rig.session.toggleVoice()
  try await waitUntil { rig.host.held.count == 1 }
  rig.host.messages.append(
    TranscriptMessage(
      localId: "m1", generation: 1, seq: "2", role: .assistant, kind: .message,
      text: "During refresh.", complete: true, promptId: "p-refresh"))
  rig.host.held[0].resume()
  try await waitUntil { rig.audio.played.count == 1 }
  #expect(await rig.voice.spoken == ["During refresh."])
  rig.audio.finishPlayback()

  // (b) After a lost connection, a reply to a prompt sent before the read lands is spoken.
  rig.host.epoch.connection += 1
  try await waitUntil { rig.host.held.count == 2 }
  try await rig.session.submit("hello").value
  rig.host.messages.append(
    TranscriptMessage(
      localId: "m2", generation: 1, seq: "3", role: .assistant, kind: .message,
      text: "While away.", complete: true, promptId: "p-away"))
  rig.host.messages.append(
    TranscriptMessage(
      localId: "m3", generation: 1, seq: "4", role: .assistant, kind: .message,
      text: "After reconnect.", complete: true, promptId: "p1"))
  rig.host.held[1].resume()
  try await waitUntil { rig.audio.played.count == 2 }
  #expect(await rig.voice.spoken == ["During refresh.", "After reconnect."])
  rig.session.close()
}
