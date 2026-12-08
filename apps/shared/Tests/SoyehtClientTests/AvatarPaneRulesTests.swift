import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

func transcriptMessage(
  _ id: String, _ text: String, complete: Bool = true, role: TranscriptRole = .assistant,
  kind: TranscriptKind = .message, subagentId: String? = nil
) -> TranscriptMessage {
  TranscriptMessage(
    localId: id, generation: 1, seq: "1", role: role, kind: kind, text: text, complete: complete,
    subagentId: subagentId)
}

@Test func theFaceListensToTheTalkerThinksWhileTheAgentWorksAndSpeaksOverBoth() {
  func state(
    _ voice: VoiceTurnState, _ phase: VoiceTurnPhase, hears: Bool = true, working: Bool = false
  ) -> AvatarState {
    AvatarPaneRule.state(voice: voice, phase: phase, hearsPerson: hears, agentWorking: working)
  }
  #expect(state(.speaking, .playing, working: true) == .speaking)
  #expect(state(.thinking, .waitingReply) == .thinking)
  #expect(state(.listening, .hearing, working: true) == .listening)
  #expect(state(.listening, .waiting) == .listening)
  // A typed prompt while the microphone waits: the agent is working, nobody is talking.
  #expect(state(.listening, .waiting, working: true) == .thinking)
  // A loop that only speaks is "listening" in its machine, which is not a face that listens.
  #expect(state(.listening, .waiting, hears: false) == .idle)
  #expect(state(.listening, .waiting, hears: false, working: true) == .thinking)
  #expect(state(.idle, .off) == .idle)
  #expect(state(.idle, .off, working: true) == .thinking)
}

@Test func theAgentIsToldHowMuchOfItsReplyWasHeardWhenTheyTalkedOverIt() {
  #expect(AvatarPaneRule.prompt(for: VoiceTurn(text: "no, the other one")) == "no, the other one")
  let heard = VoiceTurn(text: "no, the other one", heardOfInterruptedReply: "I would pick")
  #expect(
    AvatarPaneRule.prompt(for: heard)
      == "(I spoke over your last reply. I heard only: \"I would pick\")\nno, the other one")
  let nothing = VoiceTurn(text: "wait", heardOfInterruptedReply: "")
  #expect(
    AvatarPaneRule.prompt(for: nothing)
      == "(I spoke over your last reply before hearing any of it.)\nwait")
}

@Test func theReplyDiffReportsGrowthAndTheEndAndNothingOfHistoryThoughtsToolsOrOthers() {
  var diff = AvatarReplyDiff(history: [transcriptMessage("old", "An old reply.")])
  func updates(_ messages: [TranscriptMessage]) -> [AvatarReplyUpdate] {
    diff.updates(from: messages)
  }
  let thought = transcriptMessage("t1", "hmm", kind: .thought)
  let sub = transcriptMessage("s1", "helper text", subagentId: "sub")
  let prompt = transcriptMessage("u1", "hello", role: .user)
  let growing = transcriptMessage("m1", "Hi", complete: false)
  #expect(updates([transcriptMessage("old", "An old reply."), thought, sub]) == [])
  #expect(
    updates([prompt, growing]) == [
      AvatarReplyUpdate(id: "m1", markdown: "Hi", final: false)
    ])
  // The same text again is not an update.
  #expect(updates([prompt, growing]) == [])
  let finished = [transcriptMessage("m1", "Hi there.")]
  #expect(
    updates(finished) == [AvatarReplyUpdate(id: "m1", markdown: "Hi there.", final: true)])
  #expect(updates([transcriptMessage("m2", "", complete: false)]) == [])
}

@Test func aReplyThatWasCancelledIsNeverSpokenNorIsAnythingElseOfItsTurn() {
  let history = [transcriptMessage("old", "Before.")]
  var gate = AvatarSpeechGate()
  gate.begin(over: history)
  func admits(_ id: String, _ prompt: String?) -> Bool {
    gate.admits(AvatarReplyUpdate(id: id, markdown: "text", final: false), activePrompt: prompt)
  }
  #expect(!admits("old", nil))
  #expect(admits("m1", "p1"))

  // The person talked over the turn p1: its messages, new ones included, are the pane's to drop.
  gate.cancel(over: history + [transcriptMessage("m1", "text")], activePrompt: "p1")
  #expect(!admits("m1", "p1"))
  #expect(!admits("m2", "p1"))
  // The next turn is spoken again.
  #expect(admits("m3", "p2"))
  #expect(!admits("m2", "p2"))

  // A turn that had already ended leaves nothing to drop but what was there.
  gate.cancel(over: [transcriptMessage("m3", "text")], activePrompt: nil)
  #expect(!admits("m3", nil))
  #expect(admits("m4", "p3"))
}

@Test func theCaptionNamesWhatTheAvatarDoesAndGivesWayToWhyTheVoiceStopped() {
  #expect(AvatarPaneCaption.text(state: .idle, notice: nil) == nil)
  #expect(AvatarPaneCaption.text(state: .listening, notice: nil) == "Listening")
  #expect(AvatarPaneCaption.text(state: .thinking, notice: nil) == "Thinking")
  #expect(AvatarPaneCaption.text(state: .speaking, notice: nil) == "Speaking")
  #expect(AvatarPaneCaption.text(state: .speaking, notice: "No microphone") == "No microphone")
}

@MainActor @Test func theAvatarReplicaFollowsTheLibraryAndKeepsTheNewerBinding() throws {
  func binding(_ revision: String, persona: String) -> AvatarBinding {
    AvatarBinding(
      workspaceId: "w", avatarId: "a1", harness: "claude", persona: persona, revision: revision)
  }
  func avatar(_ id: String, _ name: String) -> Avatar {
    Avatar(
      avatarId: id, name: name, kind: "uploaded", sourceHash: String(repeating: "0", count: 64),
      createdAt: "2026-12-05T10:00:00Z")
  }
  func event(
    _ id: String, avatar: Avatar? = nil, binding: AvatarBinding? = nil, removed: Bool? = nil
  ) -> AvatarChangedEvent {
    AvatarChangedEvent(
      eventId: "1", at: "2026-12-05T10:00:00Z", avatarId: id, avatar: avatar,
      workspaceId: binding?.workspaceId, binding: binding, removed: removed)
  }
  let replica = AvatarReplica()
  replica.load(
    AvatarListResult(
      avatars: [avatar("a1", "Ada")], bindings: [binding("9", persona: "nine")]))
  #expect(replica.binding(for: "w")?.persona == "nine")

  // Ten is higher than nine, though "10" sorts before "9" as text.
  replica.apply(event("a1", binding: binding("10", persona: "ten")))
  #expect(replica.binding(for: "w")?.persona == "ten")
  replica.apply(event("a1", binding: binding("9", persona: "late")))
  #expect(replica.binding(for: "w")?.persona == "ten")

  replica.apply(event("a2", avatar: avatar("a2", "Bo")))
  replica.apply(event("a1", avatar: avatar("a1", "Ada Lovelace")))
  #expect(replica.avatars.map(\.name) == ["Ada Lovelace", "Bo"])
  replica.apply(event("a2", removed: true))
  #expect(replica.avatars.map(\.avatarId) == ["a1"])
  replica.forget("w")
  #expect(replica.binding(for: "w") == nil)
}

@Test func anAvatarPaneIsTheChiefAgentPaneOfAWorkspaceThatHasAnAvatar() {
  func pane(_ id: String, mode: PaneMode, role: AgentPaneRole) -> Pane {
    Pane(
      paneId: id, workspaceId: "w", name: id, cwd: "/tmp", mode: mode, state: .idle,
      source: .protocol, confidence: 1, phrase: "", generation: 1, cols: 80, rows: 24,
      record: true,
      agent: mode == .agent
        ? AgentSession(
          harness: "claude", version: "1", fingerprint: "f", options: [], authMethods: [],
          queue: [], draft: false, role: role) : nil)
  }
  #expect(AvatarPaneRule.isChiefAgent(pane("chief", mode: .agent, role: .chief)))
  #expect(!AvatarPaneRule.isChiefAgent(pane("worker", mode: .agent, role: .worker)))
  #expect(!AvatarPaneRule.isChiefAgent(pane("shell", mode: .terminal, role: .chief)))
}
