import Foundation
import Observation
import SoyehtProtocol
import Testing

@testable import SoyehtClient
@testable import SoyehtVoice

@MainActor @Observable final class AvatarPaneFakeHost: AvatarPaneHost {
  var messages: [TranscriptMessage] = []
  var active: String?
  var epoch = AvatarReadEpoch()
  @ObservationIgnored var submitted: [String] = []
  @ObservationIgnored var cancels = 0
  @ObservationIgnored var following = false
  @ObservationIgnored var refreshes = 0
  /// Whether a read of the pane lands.
  @ObservationIgnored var refreshLands = true
  @ObservationIgnored var refusal: (any Error)?
  // What the watch relay asks of it besides (`WatchRelayTests`).
  var online = true
  var permission: PermissionRequest?
  var faceVersion: UInt64 = 0
  @ObservationIgnored var onRefresh: (@MainActor () -> Void)?
  @ObservationIgnored var answers: [String] = []
  @ObservationIgnored var avatarSession: AvatarPaneSession?

  func transcript(of paneId: String) -> [TranscriptMessage] { messages }
  func activePrompt(of paneId: String) -> String? { active }
  func readEpoch(of paneId: String) -> AvatarReadEpoch { epoch }
  func refresh(_ paneId: String) async -> Bool {
    refreshes += 1
    onRefresh?()
    if holdRefreshes { await withCheckedContinuation { held.append($0) } }
    return refreshLands
  }
  /// Reads that wait to be released one by one, to land in the order a test chooses.
  @ObservationIgnored var holdRefreshes = false
  @ObservationIgnored var held: [CheckedContinuation<Void, Never>] = []
  @ObservationIgnored var removed: [String] = []
  @ObservationIgnored var removalFails = false
  func removeQueued(_ promptId: String, in paneId: String) async -> Bool {
    removed.append(promptId)
    return !removalFails
  }
  /// The engine takes the first words as `sent-1`, the next as `sent-2`.
  func submit(_ text: String, to paneId: String) async throws -> String? {
    if let refusal { throw refusal }
    submitted.append(text)
    return "sent-\(submitted.count)"
  }
  func cancelTurn(in paneId: String) { cancels += 1 }
  func follow(_ paneId: String, viewer: AgentPaneViewer, _ following: Bool) {
    self.following = following
  }
}

private struct Refused: LocalizedError {
  var errorDescription: String? { "The engine did not take it." }
}

private let noSpeaker = "There is no speaker to play the voice on."

@MainActor private final class LoopBox {
  var loop: VoiceLoopController?
}

@MainActor private final class Bench {
  let host = AvatarPaneFakeHost()
  let audio = FakeAudio()
  let recognizer = LoopFakeRecognizer()
  let voice = FakeVoice()
  let activity = ScriptedActivity()
  let defaults: UserDefaults
  let session: AvatarPaneSession
  private let box = LoopBox()
  /// The loop the session made, to drive the callbacks a person's voice would.
  var loop: VoiceLoopController? { box.loop }
  var replies: [AvatarReplyUpdate] = []

  init(speakReplies: Bool = false, history: [TranscriptMessage] = []) {
    defaults = scratchDefaults("avatar-pane")
    defaults.set(speakReplies, forKey: "soyeht.avatar.speak.w")
    host.messages = history
    let (audio, recognizer, voice, activity, box) = (audio, recognizer, voice, activity, box)
    session = AvatarPaneSession(
      paneId: "p", workspaceId: "w", avatarId: "a1", host: host, stage: nil, preferences: defaults,
      makeLoop: {
        let made = VoiceLoopController(
          audio: audio, recognizer: { recognizer }, synthesizer: voice, activity: activity,
          options: .onFakeAudio)
        box.loop = made
        return made
      })
    session.onReply = { [weak self] in self?.replies.append($0) }
  }

  func eventually(
    _ condition: @MainActor () -> Bool, sourceLocation: SourceLocation = #_sourceLocation
  ) async throws {
    try await waitUntil(condition, sourceLocation: sourceLocation)
  }

  func say(_ text: String, complete: Bool = true, id: String = "m1") {
    host.messages.removeAll { $0.localId == id }
    host.messages.append(transcriptMessage(id, text, complete: complete))
  }
}

@MainActor @Test func aReplyIsReadAloudWhileThePersonTypesOnlyWhileTheStageIsShown() async throws {
  let bench = Bench(speakReplies: true)
  // A hidden stage is a muted one: nothing is started for it.
  #expect(bench.audio.playbackOnlyCount == 0)
  bench.session.setStageShown(true)
  try await bench.eventually { bench.audio.playbackOnlyCount == 1 }
  #expect(bench.audio.startCount == 0)
  #expect(bench.host.following)

  bench.say("Hello there, friend.")
  try await bench.eventually { bench.audio.played.count == 1 }
  #expect(await bench.voice.spoken == ["Hello there, friend."])
  #expect(bench.session.state == .speaking)
  #expect(bench.replies.map(\.markdown) == ["Hello there, friend."])

  // A pane that moves: its new view arrives before the old one leaves.
  let moved = UUID()
  bench.session.setStageShown(true, viewer: moved)
  bench.session.setStageShown(false)
  #expect(bench.audio.started)
  bench.session.setStageShown(false, viewer: moved)
  try await bench.eventually { !bench.audio.started }
  // Nothing wants the replies now but the relay, which is told of them either way.
  #expect(bench.host.following)
  bench.session.onReply = nil
  #expect(!bench.host.following)
}

@MainActor @Test func whatThePaneSaidBeforeTheVoiceBeganIsHistoryAndIsNotSpoken() async throws {
  let bench = Bench(history: [transcriptMessage("old", "A reply from last week.")])
  bench.session.speakReplies = true
  bench.session.setStageShown(true)
  try await bench.eventually { bench.audio.playbackOnlyCount == 1 }
  bench.say("A new reply to read.", id: "m1")
  try await bench.eventually { bench.audio.played.count == 1 }
  #expect(await bench.voice.spoken == ["A new reply to read."])
  #expect(bench.defaults.bool(forKey: "soyeht.avatar.speak.w"))
}

@MainActor @Test func theVoiceSendsTheTurnAsAPromptAndTellsTheAgentWhatWasHeard() async throws {
  let bench = Bench()
  bench.session.toggleVoice()
  try await bench.eventually { bench.audio.startCount == 1 }
  #expect(bench.session.voiceOn)
  #expect(bench.audio.playbackOnlyCount == 0)

  bench.loop?.onTurn?(
    VoiceTurn(text: "no, the other", heardOfInterruptedReply: "I'd pick"))
  try await bench.eventually { bench.host.submitted.count == 1 }
  #expect(bench.host.submitted[0].hasSuffix("\nno, the other"))
  #expect(bench.host.submitted[0].contains("I heard only: \"I'd pick\""))

  bench.session.toggleVoice()
  try await bench.eventually { !bench.audio.started }
  #expect(!bench.session.voiceOn)
}

@MainActor @Test(arguments: [true, false])
func stoppingTheVoiceCancelsTheTurnOnlyWhileItRuns(running: Bool) async throws {
  let bench = try await Bench.talkingInATurn()
  if !running {
    // The turn is over, its words still play, and a message waits for the next turn.
    bench.say("The first words are these. And a late sentence.")
    bench.host.active = nil
    try await bench.eventually { bench.replies.last?.final == true }
  }
  try await bench.eventually { bench.audio.started && bench.session.state == .speaking }
  let stops = bench.audio.stoppedPlayback
  bench.session.interrupt()
  try await bench.eventually { bench.audio.stoppedPlayback > stops }
  #expect(bench.host.cancels == (running ? 1 : 0))

  // The next turn is spoken either way.
  bench.host.active = "p2"
  bench.say("The answer to the next turn.", id: "m2")
  try await bench.eventually { bench.audio.played.count == 2 }
  #expect(await bench.voice.spoken.last == "The answer to the next turn.")
}

@MainActor @Test func aStopBeforeTheEngineAnswersForTheWordsSaidCancelsThem() async throws {
  let bench = Bench()
  bench.session.toggleVoice()
  try await bench.eventually { bench.audio.startCount == 1 }
  bench.loop?.onTurn?(VoiceTurn(text: "hello"))
  bench.loop?.onCancelReply?()
  #expect(bench.host.cancels == 1)
}

@MainActor @Test func aTurnThatEndsAsItsVoiceIsStoppedIsNotCancelled() async throws {
  let bench = try await Bench.talkingInATurn()
  // The loop still takes the agent to be working: no look at the pane comes between these.
  bench.host.active = nil
  bench.loop?.onCancelReply?()
  #expect(bench.host.cancels == 0)
}

@MainActor @Test func aReplyThatIsCancelledCancelsTheTurnAndNoLateWordOfItIsSpoken() async throws {
  let bench = try await Bench.talkingInATurn()

  bench.loop?.onCancelReply?()
  #expect(bench.host.cancels == 1)
  bench.audio.finishPlayback()
  bench.say("The first words are these. And a late sentence. Then more.", complete: false)
  bench.say("A second message of the cancelled turn.", id: "m2")
  try await Task.sleep(for: .milliseconds(150))
  #expect(await bench.voice.spoken == ["The first words are these."])

  // The agent leaves the cancelled turn; the next one is spoken.
  bench.host.active = "p2"
  bench.say("The answer to the next turn.", id: "m3")
  try await bench.eventually { bench.audio.played.count == 2 }
}

@MainActor @Test func aRefusedPromptEndsTheWaitAndSaysWhy() async throws {
  let bench = Bench()
  bench.host.refusal = Refused()
  bench.session.toggleVoice()
  try await bench.eventually { bench.audio.startCount == 1 }
  bench.loop?.onTurn?(VoiceTurn(text: "hello"))
  try await bench.eventually { bench.session.notice == "The engine did not take it." }
  #expect(bench.loop?.state == .listening)
}

@MainActor @Test func aMicrophoneThatCannotStartLeavesTheVoiceOffWithTheReason() async throws {
  let bench = Bench()
  bench.audio.startError = VoiceAudioError.noInput
  bench.session.toggleVoice()
  try await bench.eventually { bench.session.notice != nil }
  #expect(!bench.session.voiceOn)
  #expect(bench.session.notice == "There is no microphone to listen with.")
}

@MainActor @Test func aRefusedConversationCostsTheConversationAndRepliesAreStillReadAloud()
  async throws
{
  let bench = try await Bench.reading()
  bench.say("Said before the press.", id: "m1")
  try await bench.eventually { bench.audio.played.count == 1 }
  bench.audio.finishPlayback()

  bench.recognizer.authorization = .denied(.microphone)
  bench.session.toggleVoice()
  try await bench.eventually { bench.session.notice != nil }
  #expect(!bench.session.voiceOn && bench.session.speakReplies)
  #expect(bench.session.notice == refusedMicrophone)

  bench.say("Said after the refusal.", id: "m2")
  try await bench.eventually { bench.audio.played.count == 2 }
  #expect(await bench.voice.spoken == ["Said before the press.", "Said after the refusal."])
  #expect(bench.audio.startCount == 0, "the microphone never opened")
  #expect(bench.session.notice == refusedMicrophone, "the microphone is still refused")

  // Allowed now: the next press starts, and the notice is no longer true.
  bench.recognizer.authorization = .authorized
  bench.session.toggleVoice()
  try await bench.eventually { bench.audio.startCount == 1 }
  #expect(bench.session.voiceOn && bench.session.notice == nil)
}

@MainActor @Test func aReplyThatCameWhileTheMicrophoneWasAskedForIsReadWhole() async throws {
  for access in [DictationAuthorization.denied(.microphone), .authorized] {
    let bench = try await Bench.reading()
    bench.recognizer.held = true
    bench.session.toggleVoice()
    try await bench.eventually { !bench.recognizer.gates.isEmpty }
    bench.say("Said while you were asked. And", complete: false)
    try await bench.eventually { !bench.replies.isEmpty }
    bench.say("Said while you were asked. And its end.")
    try await bench.eventually { bench.replies.last?.final == true }

    bench.recognizer.authorization = access
    bench.recognizer.release()
    try await bench.eventually { bench.audio.played.count == 1 }
    bench.audio.finishPlayback()
    try await bench.eventually { bench.audio.played.count == 2 }
    #expect(await bench.voice.spoken == ["Said while you were asked.", "And its end."])
  }
}

@MainActor @Test func aConversationWhoseAudioStoppedGivesWayToReadingAloud() async throws {
  let bench = try await Bench.talkingInATurn(reading: true)
  let before = bench.audio.playbackOnlyCount
  bench.audio.onFailure?("The audio device was removed.")
  try await bench.eventually { bench.audio.playbackOnlyCount == before + 1 }
  #expect(!bench.session.voiceOn && bench.session.speakReplies)
  #expect(bench.session.notice == "The audio device was removed.")

  // The reply that was being said is history, and is not said again from its beginning.
  bench.say("The first words are these. And a late sentence.")
  bench.host.active = nil
  bench.say("The next reply.", id: "m2")
  try await bench.eventually { bench.audio.played.count == 2 }
  #expect(await bench.voice.spoken.last == "The next reply.")
  #expect(await !bench.voice.spoken.contains("And a late sentence."))
}

@MainActor @Test func readingAloudThatCannotStartGoesOutAndSaysWhy() async throws {
  let bench = Bench(speakReplies: true)
  bench.audio.startError = VoiceAudioError.noOutput
  bench.session.setStageShown(true)
  try await bench.eventually { !bench.session.speakReplies }
  #expect(bench.session.notice == noSpeaker)
  #expect(!bench.defaults.bool(forKey: "soyeht.avatar.speak.w"))
}

/// What the system does to a reply that is read aloud when the phone rings.
private let aCall = "The conversation was interrupted by another app or a call."

@MainActor @Test func aCallEndsTheReplyBeingReadAndTheNextOneIsReadWithNoPress() async throws {
  let bench = try await Bench.reading()
  try await bench.beginAReply()
  bench.audio.onFailure?(aCall)
  try await bench.eventually { bench.audio.playbackOnlyCount == 2 }
  #expect(bench.session.speakReplies && bench.defaults.bool(forKey: "soyeht.avatar.speak.w"))
  #expect(bench.session.notice == nil, "there was no conversation to speak of")

  bench.say("The first words are these. And a late sentence.")
  bench.say("The next reply.", id: "m2")
  try await bench.eventually { bench.audio.played.count == 2 }
  #expect(await bench.voice.spoken.last == "The next reply.")
  #expect(await !bench.voice.spoken.contains("And a late sentence."))
  #expect(bench.session.notice == nil)
}

@MainActor @Test func aCallAfterAnotherPanePutTheSpeakerButtonOutLeavesNoNotice() async throws {
  let bench = try await Bench.reading()
  // Another avatar pane of the workspace shares the preference; this one still reads.
  bench.defaults.set(false, forKey: "soyeht.avatar.speak.w")
  bench.audio.onFailure?(aCall)
  bench.say("Said after the call.", id: "m2")
  try await bench.eventually { bench.replies.last?.id == "m2" }
  #expect(bench.session.notice == nil && !bench.session.speakReplies)
  #expect(bench.audio.playbackOnlyCount == 1 && bench.audio.played.isEmpty)
}

@MainActor @Test(arguments: [false, true])
func aCallAfterWhichNothingCanBeReadPutsTheSpeakerButtonOutAndSaysWhyOnce(atASentence: Bool)
  async throws
{
  let bench = try await Bench.reading()
  if atASentence {
    bench.audio.playError = VoiceAudioError.noOutput
  } else {
    bench.audio.startError = VoiceAudioError.noOutput
  }
  bench.audio.onFailure?(aCall)
  if atASentence {
    try await bench.eventually { bench.audio.playbackOnlyCount == 2 }
    #expect(bench.session.speakReplies && bench.session.notice == nil)
    bench.say("The next reply.", id: "m2")
  }
  try await bench.eventually { !bench.session.speakReplies }
  #expect(bench.session.notice == noSpeaker)
  #expect(!bench.defaults.bool(forKey: "soyeht.avatar.speak.w"))

  bench.session.dismissNotice()
  bench.say("Another reply.", id: "m3")
  try await bench.eventually { bench.replies.last?.id == "m3" }
  #expect(bench.session.notice == nil && !bench.audio.started)
}

@MainActor @Test func aSentenceWithNoSpeakerPutsTheSpeakerButtonOutAndIsToldOnce() async throws {
  let bench = try await Bench.reading()
  bench.audio.playError = VoiceAudioError.noOutput
  bench.say("One. Two of them. Three of them.")
  try await bench.eventually { !bench.session.speakReplies }
  #expect(bench.session.notice == noSpeaker)
  #expect(!bench.audio.started)

  // Closed, it does not come back with the next reply.
  bench.session.dismissNotice()
  bench.say("Another reply.", id: "m2")
  try await bench.eventually { bench.replies.last?.id == "m2" }
  #expect(bench.session.notice == nil)

  // A speaker again, and the button pressed: what comes after is read.
  bench.audio.playError = nil
  bench.session.speakReplies = true
  try await bench.eventually { bench.audio.playbackOnlyCount == 2 }
  bench.say("Heard again.", id: "m3")
  try await bench.eventually { bench.audio.played.count == 1 }
  #expect(bench.session.notice == nil)
}

@MainActor @Test func aConversationWithNoSpeakerGoesOnAndItsNoticeStaysClosed() async throws {
  let bench = Bench(speakReplies: true)
  bench.session.setStageShown(true)
  bench.session.toggleVoice()
  try await bench.eventually { bench.audio.startCount == 1 }
  bench.audio.playError = VoiceAudioError.noOutput
  bench.say("Nobody hears this.")
  try await bench.eventually { bench.session.notice == noSpeaker }
  #expect(bench.session.voiceOn && bench.session.speakReplies && bench.audio.started)

  bench.session.dismissNotice()
  bench.host.active = "p1"
  try await bench.eventually { bench.session.state == .thinking }
  #expect(bench.session.notice == nil, "a look at the same failure does not say it again")
}

@MainActor @Test func aTypedTurnThatEndsWithNothingToSayEndsTheFaceThinking() async throws {
  let bench = try await Bench.reading()
  #expect(bench.session.state == .idle)
  bench.host.active = "p1"
  try await bench.eventually { bench.session.state == .thinking }
  bench.host.active = nil
  try await bench.eventually { bench.session.state == .idle }
}

@MainActor @Test func aLoopThatOnlySpeaksOpensNoMicrophoneAndReadsTheReplyAloud() async throws {
  let (audio, voice) = (FakeAudio(), FakeVoice())
  let loop = VoiceLoopController(
    audio: audio, recognizer: { LoopFakeRecognizer() }, synthesizer: voice,
    activity: ScriptedActivity())
  try loop.startSpeaking()
  #expect(audio.playbackOnlyCount == 1 && audio.startCount == 0)
  #expect(!loop.listens && loop.phase == .waiting)

  loop.replyUpdated("Hello there, friend. How are you?", final: true, id: "m1")
  for expected in 1...2 {
    await settle { audio.played.count >= expected }
    #expect(audio.played.count == expected)
    audio.finishPlayback()
  }
  #expect(await voice.spoken == ["Hello there, friend.", "How are you?"])
  loop.stop()
  #expect(!audio.started)
}

@MainActor @Test func whatTheAgentSaidWhileTheConnectionWasAwayIsHistoryAndNotSpoken() async throws
{
  let bench = try await Bench.reading()
  bench.say("Said before the connection was lost.", id: "m1")
  try await bench.eventually { bench.audio.played.count == 1 }
  bench.audio.finishPlayback()

  // The connection is lost and comes back: the read brings a reply that finished meanwhile.
  bench.host.messages.append(transcriptMessage("m2", "Finished while away."))
  let reads = bench.host.refreshes
  bench.host.epoch.connection += 1
  // The read the new connection asks for has landed: the fake's read returns at once, so the
  // session has taken what it brought before the count moves. (A reply said before that is history
  // too, so the next one must wait for it; a count that already held the start's reads did not.)
  try await bench.eventually { bench.host.refreshes > reads }
  // What the read brought is not spoken, however long the main actor takes to get to it.
  try await Task.sleep(for: .milliseconds(150))
  #expect(bench.audio.played.count == 1)

  bench.say("Said now, with the connection back.", id: "m3")
  try await bench.eventually { bench.audio.played.count == 2 }
  #expect(await bench.voice.spoken.last == "Said now, with the connection back.")
}

@MainActor @Test func aClosedSessionStaysClosedWhenItsStageDisappearsAfterwards() async throws {
  let bench = try await Bench.reading()
  bench.session.close()
  try await bench.eventually { !bench.audio.started }
  // The phone's stage goes away after the pane's session was closed: nothing starts again.
  bench.session.setStageShown(false)
  bench.session.setStageShown(true)
  bench.session.toggleVoice()
  try await Task.sleep(for: .milliseconds(150))
  #expect(!bench.session.voiceOn)
  #expect(!bench.audio.started)
  #expect(bench.audio.playbackOnlyCount == 1 && bench.audio.startCount == 0)
  #expect(!bench.host.following)
}

@MainActor @Test func aSessionDoesNotOutliveTheAvatarOrTheChiefPaneItWasMadeFor() throws {
  let client = EngineClient(socket: "/tmp/sn-avatar-panes/engine.sock")
  func pane(role: AgentPaneRole) -> Pane {
    Pane(
      paneId: "p", workspaceId: "w", name: "Ada", cwd: "/tmp", mode: .agent, state: .idle,
      source: .protocol, confidence: 1, phrase: "", generation: 1, cols: 80, rows: 24,
      record: true,
      agent: AgentSession(
        harness: "claude", version: "1", fingerprint: "f", options: [], authMethods: [],
        queue: [], draft: false, role: role))
  }
  func bind(_ avatarId: String, revision: String) {
    client.avatars.load(
      AvatarListResult(
        avatars: [],
        bindings: [
          AvatarBinding(
            workspaceId: "w", avatarId: avatarId, harness: "claude", persona: "", revision: revision
          )
        ]))
  }
  let chief = pane(role: .chief)
  client.panes = [chief]
  bind("a1", revision: "1")
  let first = try #require(client.avatarPanes.session(for: chief, in: client))
  #expect(client.avatarPanes.session(for: chief, in: client) === first)

  // Another avatar: the old session is closed and a new one is made.
  bind("a2", revision: "2")
  client.avatarPanes.settle(in: client)
  let second = try #require(client.avatarPanes.session(for: chief, in: client))
  #expect(second !== first && second.avatarId == "a2")

  // A pane that is no longer the chief is no avatar pane: nothing is kept for it.
  client.panes = [pane(role: .worker)]
  client.avatarPanes.settle(in: client)
  #expect(client.avatarPanes.session(for: pane(role: .worker), in: client) == nil)
}

extension Bench {
  /// Reading the replies aloud with the stage shown: the loop that only speaks has started.
  fileprivate static func reading() async throws -> Bench {
    let bench = Bench(speakReplies: true)
    bench.session.setStageShown(true)
    try await bench.eventually { bench.audio.playbackOnlyCount == 1 }
    return bench
  }

  /// The person talks, the agent is in a turn, and its reply has begun to be spoken.
  fileprivate static func talkingInATurn(reading: Bool = false) async throws -> Bench {
    let bench = Bench(speakReplies: reading)
    bench.session.setStageShown(reading)
    bench.session.toggleVoice()
    try await bench.eventually { bench.audio.startCount == 1 }
    bench.host.active = "p1"
    try await bench.beginAReply()
    return bench
  }

  /// A reply that is not whole yet, with its first sentence being spoken.
  fileprivate func beginAReply() async throws {
    say("The first words are these. And a", complete: false)
    try await eventually { audio.played.count == 1 }
  }

  /// Lets every sentence that plays end, until nothing more starts for a while.
  fileprivate func playEverything() async throws {
    for _ in 0..<60 {
      audio.finishPlayback()
      try await Task.sleep(for: .milliseconds(5))
    }
  }
}

@MainActor @Test func aReplyBeingSpokenWhenTheConnectionDroppedGoesOnAndOneThatBeganAwayIsHistory()
  async throws
{
  let bench = try await Bench.reading()
  try await bench.beginAReply()
  // The connection drops and begins again while the voice is in the reply: the read brings the
  // rest of it, and another reply that began and ended while nobody was connected.
  bench.say("The first words are these. And a late sentence. Then the end.", complete: true)
  bench.host.messages.append(transcriptMessage("m2", "Finished while away."))
  bench.host.epoch.connection += 1
  try await bench.eventually { bench.host.refreshes >= 2 }
  try await bench.playEverything()
  let spoken = await bench.voice.spoken
  #expect(spoken.first == "The first words are these.")
  #expect(spoken.contains { $0.contains("late sentence") })
  #expect(!spoken.contains { $0.contains("Finished while away") })
  // The relay is told of it all the same: the voice is not the only one that wants the replies.
  #expect(bench.replies.map(\.markdown).contains("Finished while away."))
}

@MainActor @Test func aTurnCancelledBeforeTheConnectionDroppedStaysCancelled() async throws {
  let bench = try await Bench.talkingInATurn()
  bench.loop?.onCancelReply?()
  bench.audio.finishPlayback()
  bench.host.epoch.connection += 1
  try await bench.eventually { bench.host.refreshes >= 2 }
  try await bench.theCancelledTurnGoesOnAndTheNextIsSpoken()
}

extension Bench {
  /// The agent goes on with the turn that was cancelled: nothing of it is spoken, and the turn
  /// that follows it is.
  fileprivate func theCancelledTurnGoesOnAndTheNextIsSpoken() async throws {
    say("Another message of the cancelled turn.", id: "m2")
    try await Task.sleep(for: .milliseconds(150))
    #expect(await voice.spoken == ["The first words are these."])
    host.active = "p2"
    say("The next turn.", id: "m3")
    try await eventually { audio.played.count == 2 }
  }
}

@MainActor @Test func aReadThatDoesNotLandIsAskedForAgainWhenThePaneHasNewsAndNotWithoutEnd()
  async throws
{
  let bench = Bench(speakReplies: true)
  bench.host.refreshLands = false
  bench.session.setStageShown(true)
  try await bench.eventually { bench.host.refreshes >= 1 }
  // The pane has news: the read is asked for again, a few times and not without end.
  for turn in 0..<8 {
    bench.host.active = turn.isMultiple(of: 2) ? "p1" : nil
    try await Task.sleep(for: .milliseconds(30))
  }
  let asked = bench.host.refreshes
  #expect(asked <= ClientPolicy.capsFollowedReadTries + 1, "the relay and the voice each ask first")
  for turn in 0..<4 {
    bench.host.active = turn.isMultiple(of: 2) ? "p3" : nil
    try await Task.sleep(for: .milliseconds(30))
  }
  #expect(bench.host.refreshes == asked, "and no more")
  // The connection begins again: the read is asked for, and this one lands.
  bench.host.refreshLands = true
  bench.host.epoch.connection += 1
  try await bench.eventually { bench.host.refreshes > asked }
  bench.say("Now.", id: "m1")
  try await bench.eventually { bench.audio.played.count == 1 }
}

@MainActor @Test
func aSessionTheEngineLoadsAgainChangesTheEpochOfItsPaneAloneAndAConnectionThatOfEveryPane() throws
{
  let client = EngineClient(socket: "/tmp/sn-avatar-epoch/engine.sock")
  let started = try JSONDecoder().decode(
    JsonValue.self,
    from: Data(
      """
      {"eventId": "9", "at": "2026-12-05T10:00:00Z", "paneId": "p", "harness": "claude",
       "version": "1", "sessionId": "s2", "generation": 2, "options": []}
      """.utf8))
  let before = (client.agentReadEpoch(of: "p"), client.agentReadEpoch(of: "q"))
  try client.applyAgentEvent(.paneSessionStarted, started)
  #expect(client.agentReadEpoch(of: "p").replays != before.0.replays)
  #expect(client.agentReadEpoch(of: "q") == before.1)
  // A connection that begins changes the epoch of every pane, and no pane's replays.
  let loaded = client.agentReadEpoch(of: "p")
  client.connectionRevision &+= 1
  #expect(client.agentReadEpoch(of: "p").connection != loaded.connection)
  #expect(client.agentReadEpoch(of: "p").replays == loaded.replays)
  #expect(client.agentReadEpoch(of: "q").connection != before.1.connection)
}

/// A reply was said, the pane is read for a connection that began (A) and, before it lands, its
/// session is loaded again (B). The reads land in the order `order` gives, and the replay is
/// stored by the time the read B lands.
@MainActor private func replayBetweenTwoReads(landing order: [Int]) async throws {
  let bench = try await Bench.reading()
  bench.say("Said before.", id: "m1")
  try await bench.eventually { bench.audio.played.count == 1 }
  bench.audio.finishPlayback()
  bench.host.holdRefreshes = true
  let before = bench.host.refreshes
  bench.host.epoch.connection += 1
  try await bench.eventually { bench.host.held.count == 1 }
  bench.host.epoch.replays += 1
  try await bench.eventually { bench.host.held.count == 2 }
  #expect(bench.host.refreshes == before + 2)
  let replay = [
    transcriptMessage("m10", "Said before."), transcriptMessage("m11", "Said before too."),
  ]
  for index in order {
    if index == 1 { bench.host.messages = replay }
    bench.host.held[index].resume()
    try await Task.sleep(for: .milliseconds(50))
  }
  try await bench.playEverything()
  #expect(await bench.voice.spoken == ["Said before."])
  #expect(bench.replies.map(\.markdown) == ["Said before."])
  bench.say("Now.", id: "m12")
  try await bench.eventually { bench.audio.played.count == 2 }
}

@MainActor @Test func aReadAskedBeforeASessionReplayAndLandingAfterItIsNotTheReadOfTheReplay()
  async throws
{
  try await replayBetweenTwoReads(landing: [0, 1])
}

@MainActor @Test func aReadAskedBeforeASessionReplayAndLandingAfterItsReadChangesNothing()
  async throws
{
  try await replayBetweenTwoReads(landing: [1, 0])
}

@MainActor @Test func aVoiceThatBeganWhileItsReadWasLostMakesWhatThePaneHeldHistoryWhenAReadLands()
  async throws
{
  let bench = Bench(speakReplies: true)
  try await bench.eventually { bench.host.refreshes >= 1 }
  // A reply is under way before the voice begins.
  bench.say("First part.", complete: false)
  bench.host.holdRefreshes = true
  bench.session.setStageShown(true)
  try await bench.eventually { bench.host.held.count == 1 }
  // The pane is read again before that read lands: it is dropped, and the voice starts all the same.
  bench.host.epoch.connection += 1
  try await bench.eventually { bench.host.held.count == 2 }
  bench.host.held[0].resume()
  try await bench.eventually { bench.audio.playbackOnlyCount == 1 }
  // The reply goes on while the read that lands is on its way: it is still history for the voice.
  bench.say("First part. Second part.", complete: true)
  bench.host.held[1].resume()
  try await bench.playEverything()
  #expect(await bench.voice.spoken.isEmpty, "what the pane held when the voice began is not for it")
}

@MainActor @Test func aVoiceThatBeganOnACurrentPaneWhoseReadFailedTakesWhatItHeldAsHistory()
  async throws
{
  let bench = Bench(speakReplies: true)
  try await bench.eventually { bench.host.refreshes >= 1 }
  bench.say("First part.", complete: false)
  bench.host.refreshLands = false
  bench.session.setStageShown(true)
  try await bench.eventually { bench.audio.playbackOnlyCount == 1 }
  bench.say("First part. Second part.", complete: true)
  try await bench.playEverything()
  #expect(await bench.voice.spoken.isEmpty, "a reply under way when the voice began is not for it")
}

@MainActor @Test func aRetryOfTheReadOfAVoiceThatBeganDoesNotCutAReplyThatIsForIt() async throws {
  let bench = Bench(speakReplies: true)
  try await bench.eventually { bench.host.refreshes >= 1 }
  bench.host.holdRefreshes = true
  bench.session.setStageShown(true)
  try await bench.eventually { bench.host.held.count == 1 }
  // The read of the voice that began fails, and the retry waits to land.
  bench.host.refreshLands = false
  bench.host.held[0].resume()
  try await bench.eventually { bench.audio.playbackOnlyCount == 1 }
  bench.host.active = "p1"
  try await bench.eventually { bench.host.held.count == 2 }
  // A reply begins after the voice did, and the retry lands in the middle of it.
  bench.say("The first sentence here. And", complete: false)
  try await bench.eventually { bench.audio.played.count == 1 }
  bench.host.refreshLands = true
  bench.host.held[1].resume()
  try await Task.sleep(for: .milliseconds(50))
  bench.say("The first sentence here. And the end.", complete: true)
  try await bench.playEverything()
  let spoken = await bench.voice.spoken
  #expect(
    spoken.contains { $0.contains("the end") }, "the voice goes on with a reply that is for it")
}

@MainActor @Test func aVoiceThatEndsBeforeItsReadIsAskedForAsksNothingAndLeavesNothingPending()
  async throws
{
  let bench = Bench(speakReplies: true)
  try await bench.eventually { bench.host.refreshes >= 1 }
  let reads = bench.host.refreshes
  // On, then off, before the work that begins the voice runs.
  bench.session.setStageShown(true)
  bench.session.setStageShown(false)
  try await Task.sleep(for: .milliseconds(50))
  #expect(bench.host.refreshes == reads && !bench.session.voiceStartPending)
  #expect(bench.audio.playbackOnlyCount == 0)
}

@MainActor @Test func aSessionClosedWhileItsVoiceWaitsForItsReadLeavesNothingPending() async throws
{
  let bench = Bench(speakReplies: true)
  try await bench.eventually { bench.host.refreshes >= 1 }
  bench.host.holdRefreshes = true
  bench.host.epoch.connection += 1
  try await bench.eventually { bench.host.held.count == 1 }
  bench.session.setStageShown(true)
  try await bench.eventually { bench.host.held.count == 2 }
  #expect(bench.session.voiceStartPending)
  bench.session.close()
  #expect(!bench.session.voiceStartPending)
}

@MainActor @Test func aCancelledTurnStaysCancelledWhenTheMicOffBeginsAVoiceInTheSameTurn()
  async throws
{
  let bench = try await Bench.talkingInATurn(reading: true)
  bench.loop?.onCancelReply?()
  bench.audio.finishPlayback()
  // The microphone goes off while p1 is still active: the voice that only reads begins.
  bench.session.toggleVoice()
  try await bench.eventually { bench.audio.playbackOnlyCount == 1 }
  try await bench.theCancelledTurnGoesOnAndTheNextIsSpoken()
}

@MainActor @Test func aVoiceTurnedOnOffAndOnBeforeItsFirstReadReturnsStartsOneLoop() async throws {
  let bench = Bench()
  bench.host.holdRefreshes = true
  for _ in 0..<3 { bench.session.toggleVoice() }
  try await bench.eventually { !bench.host.held.isEmpty }
  try await Task.sleep(for: .milliseconds(50))
  for read in bench.host.held { read.resume() }
  try await bench.eventually { bench.audio.startCount >= 1 }
  try await Task.sleep(for: .milliseconds(100))
  #expect(bench.audio.startCount == 1, "the loop the voice replaced does not start")
}
