import Foundation
import SoyehtProtocol

/// The avatar domain on the wire: `EngineClient` asks, `AvatarReplica` keeps the answers.
extension EngineClient {
  /// Reads the library and the bindings, from an engine that offers `avatars`.
  func loadAvatars() async throws {
    guard engineOffers(.avatars) else { return }
    avatars.load(
      try await request(.avatarList, .encoded(AvatarListParams())).decoded(AvatarListResult.self))
  }

  func applyAvatarEvent(_ params: JsonValue) throws {
    avatars.apply(try params.decoded(AvatarChangedEvent.self))
  }

  /// The pane of the workspace's avatar: its chief agent pane, when the workspace has an avatar.
  public func avatarPane(in workspaceId: String) -> Pane? {
    guard avatars.binding(for: workspaceId) != nil else { return nil }
    return panes.first { AvatarPaneRule.isChiefAgent($0) && $0.workspaceId == workspaceId }
  }

  /// The binding behind `pane` when it is its workspace's avatar pane.
  public func avatarBinding(of pane: Pane) -> AvatarBinding? {
    guard AvatarPaneRule.isChiefAgent(pane) else { return nil }
    return avatars.binding(for: pane.workspaceId)
  }
}

/// The avatar panes of a client, one session each: the voice and the face outlive the view that
/// shows them, so a pane that is redrawn or moved does not hang up on the person.
@MainActor final class AvatarPaneSessions {
  private var sessions: [String: AvatarPaneSession] = [:]

  func session(
    for paneId: String, make: () -> AvatarPaneSession
  ) -> AvatarPaneSession {
    if let held = sessions[paneId] { return held }
    let made = make()
    sessions[paneId] = made
    return made
  }

  func close(_ paneId: String) { sessions.removeValue(forKey: paneId)?.close() }

  func closeAll() {
    for session in sessions.values { session.close() }
    sessions = [:]
  }
}

extension EngineClient: AvatarPaneHost {
  /// The conversation with the avatar of `pane`, which the pane's view and its controls share.
  /// Nil when `pane` is not an avatar pane.
  public func avatarSession(for pane: Pane) -> AvatarPaneSession? {
    guard let binding = avatarBinding(of: pane) else { return nil }
    return avatarSessions.session(for: pane.paneId) {
      let kit = AvatarVoiceKit.installed
      return AvatarPaneSession(
        paneId: pane.paneId, workspaceId: pane.workspaceId, host: self,
        stage: kit.faces.folder(for: binding.avatarId).map { AvatarStageModel(folder: $0) },
        makeLoop: { [weak self] in
          let current = self?.avatars.binding(for: pane.workspaceId) ?? binding
          let voice = current.voice ?? self?.avatars.avatar(current.avatarId)?.voice
          return kit.makeLoop(binding: current, voice: voice)
        })
    }
  }

  func transcript(of paneId: String) -> [TranscriptMessage] {
    agentPanes[paneId]?.messages ?? []
  }

  func activePrompt(of paneId: String) -> String? { pane(paneId)?.agent?.activePromptId }

  func submit(_ text: String, to paneId: String) async throws {
    try await sendPromptNow(paneId, text: text)
  }

  func cancelTurn(in paneId: String) { cancelAgent(paneId) }

  func follow(_ paneId: String, viewer: AgentPaneViewer, _ following: Bool) {
    agentPaneShown(viewer, paneId, following)
  }

  func refresh(_ paneId: String) async {
    do {
      try await loadAgentConversation(paneId)
    } catch {
      ClientDiagnostics.reportOnce("avatar_refresh_failed", key: paneId, error: error)
    }
  }
}
