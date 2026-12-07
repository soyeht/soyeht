import Foundation
import Observation
import SoyehtProtocol
import Testing

@testable import SoyehtClient
@testable import SoyehtVoice

@MainActor @Observable private final class FakeHost: AvatarPaneHost {
  var messages: [TranscriptMessage] = []
  var active: String?
  var revision: UInt64 = 0
  @ObservationIgnored var submitted: [String] = []
  @ObservationIgnored var cancels = 0
  @ObservationIgnored var following = false
  @ObservationIgnored var refreshes = 0
  @ObservationIgnored var refusal: (any Error)?

  func transcript(of paneId: String) -> [TranscriptMessage] { messages }
  func activePrompt(of paneId: String) -> String? { active }
  func connectionRevision() -> UInt64 { revision }
  func refresh(_ paneId: String) async { refreshes += 1 }
  func submit(_ text: String, to paneId: String) async throws {
    if let refusal { throw refusal }
    submitted.append(text)
  }
  func cancelTurn(in paneId: String) { cancels += 1 }
  func follow(_ paneId: String, viewer: AgentPaneViewer, _ following: Bool) {
    self.following = following
  }
}

private struct Refused: LocalizedError {
  var errorDescription: String? { "The engine did not take it." }
}

@MainActor private final class LoopBox {
  var loop: VoiceLoopController?
}

@MainActor private final class Bench {
  let host = FakeHost()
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
    let suite = "avatar-pane-\(UUID().uuidString)"
    defaults = UserDefaults(suiteName: suite) ?? .standard
    defaults.removePersistentDomain(forName: suite)
    defaults.set(speakReplies, forKey: "soyeht.avatar.speak.w")
    host.messages = history
    let (audio, recognizer, voice, activity, box) = (audio, recognizer, voice, activity, box)
    session = AvatarPaneSession(
      paneId: "p", workspaceId: "w", avatarId: "a1", host: host, stage: nil, preferences: defaults,
      makeLoop: {
        let made = VoiceLoopController(
          audio: audio, recognizer: { recognizer }, synthesizer: voice, activity: activity)
        box.loop = made
        return made
      })
    session.onReply = { [weak self] in self?.replies.append($0) }
  }

  func eventually(_ condition: @MainActor () -> Bool) async throws {
    // Counted in turns of the loop, not in time: a busy main actor must not use up the wait.
    var turns = 0
    while !condition(), turns < 2_000 {
      turns += 1
      try await Task.sleep(for: .milliseconds(5))
    }
    #expect(condition())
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

  bench.session.setStageShown(false)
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

@MainActor @Test func aReplyThatIsCancelledCancelsTheTurnAndNoLateWordOfItIsSpoken() async throws {
  let bench = Bench()
  bench.session.toggleVoice()
  try await bench.eventually { bench.audio.startCount == 1 }
  bench.host.active = "p1"
  bench.say("The first words are these. And a", complete: false)
  try await bench.eventually { bench.audio.played.count == 1 }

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

@MainActor @Test func aTypedTurnThatEndsWithNothingToSayEndsTheFaceThinking() async throws {
  let bench = Bench(speakReplies: true)
  bench.session.setStageShown(true)
  try await bench.eventually { bench.audio.playbackOnlyCount == 1 }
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
    for _ in 0..<400 where audio.played.count < expected {
      try await Task.sleep(for: .milliseconds(5))
    }
    #expect(audio.played.count == expected)
    audio.finishPlayback()
  }
  #expect(await voice.spoken == ["Hello there, friend.", "How are you?"])
  loop.stop()
  #expect(!audio.started)
}

@MainActor @Test func whatTheAgentSaidWhileTheConnectionWasAwayIsHistoryAndNotSpoken() async throws
{
  let bench = Bench(speakReplies: true)
  bench.session.setStageShown(true)
  try await bench.eventually { bench.audio.playbackOnlyCount == 1 }
  bench.say("Said before the connection was lost.", id: "m1")
  try await bench.eventually { bench.audio.played.count == 1 }
  bench.audio.finishPlayback()

  // The connection is lost and comes back: the read brings a reply that finished meanwhile.
  bench.host.messages.append(transcriptMessage("m2", "Finished while away."))
  bench.host.revision += 1
  try await bench.eventually { bench.host.refreshes >= 2 }
  try await Task.sleep(for: .milliseconds(150))
  #expect(bench.audio.played.count == 1)

  bench.say("Said now, with the connection back.", id: "m3")
  try await bench.eventually { bench.audio.played.count == 2 }
  #expect(await bench.voice.spoken.last == "Said now, with the connection back.")
}

@MainActor @Test func aClosedSessionStaysClosedWhenItsStageDisappearsAfterwards() async throws {
  let bench = Bench(speakReplies: true)
  bench.session.setStageShown(true)
  try await bench.eventually { bench.audio.playbackOnlyCount == 1 }
  bench.session.close()
  try await bench.eventually { !bench.audio.started }
  // The phone's stage goes away after the pane's session was closed: nothing starts again.
  bench.session.setStageShown(false)
  bench.session.setStageShown(true)
  bench.session.toggleVoice()
  try await Task.sleep(for: .milliseconds(150))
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
