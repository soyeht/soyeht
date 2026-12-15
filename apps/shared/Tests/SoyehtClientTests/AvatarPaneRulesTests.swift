import Foundation
import SoyehtProtocol
import SoyehtTheme
import Testing

@testable import SoyehtClient

/// A message of the transcript. Its place follows its name: `old` first, then `m1`, `m2`.
func transcriptMessage(
  _ id: String, _ text: String, complete: Bool = true, role: TranscriptRole = .assistant,
  kind: TranscriptKind = .message, subagentId: String? = nil
) -> TranscriptMessage {
  let seq = String(UInt64(id.drop(while: \.isLetter)).map { $0 + 1 } ?? 1)
  return TranscriptMessage(
    localId: id, generation: 1, seq: seq, role: role, kind: kind, text: text, complete: complete,
    subagentId: subagentId)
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

@MainActor @Test func aListReadBeforeAnEventDoesNotUndoIt() {
  func binding(_ revision: String) -> AvatarBinding {
    AvatarBinding(
      workspaceId: "w", avatarId: "a1", harness: "claude", persona: revision, revision: revision)
  }
  let replica = AvatarReplica()
  replica.load(AvatarListResult(avatars: [], bindings: [binding("5")]))
  replica.load(AvatarListResult(avatars: [], bindings: [binding("4")]))
  #expect(replica.binding(for: "w")?.persona == "5")
  replica.load(AvatarListResult(avatars: [], bindings: [binding("6")]))
  #expect(replica.binding(for: "w")?.persona == "6")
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

@Test func aShortPaneShrinksTheAvatarStageBeforeTheConversation() {
  let full = DesignTokens.Layout.avatarStageHeight
  let collapsed = DesignTokens.Layout.avatarStageCollapsedHeight
  let kept = CGFloat(
    PaneLayoutContentMetrics.agentControlsFixtureHeight
      + PaneLayoutContentMetrics.agentDividerHeight
      + PaneLayoutContentMetrics.agentTranscriptFixtureHeight
      + PaneLayoutContentMetrics.agentComposerFixtureHeight)
  #expect(AvatarPaneRule.stageHeight(bodyHeight: nil) == full)
  #expect(AvatarPaneRule.stageHeight(bodyHeight: 2000) == full)
  #expect(AvatarPaneRule.stageHeight(bodyHeight: kept + full - 40) == full - 40)
  #expect(AvatarPaneRule.stageHeight(bodyHeight: kept + full - 40) < full)
  #expect(AvatarPaneRule.stageHeight(bodyHeight: 300) == collapsed)
  #expect(AvatarPaneRule.stageHeight(bodyHeight: 0) == collapsed)
}
