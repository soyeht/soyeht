import Foundation
import SoyehtProtocol

/// The avatar panes of a client, one session each: the voice and the face outlive the view that
/// shows them, so a pane that is redrawn or moved does not hang up on the person.
@MainActor public final class AvatarPanes {
  private var sessions: [String: AvatarPaneSession] = [:]

  init() {}

  /// The conversation with the avatar of `pane`, which the pane's view and its controls share.
  /// Nil when `pane` is not an avatar pane (its workspace has no avatar, or it is not the chief).
  public func session(for pane: Pane, in client: EngineClient) -> AvatarPaneSession? {
    guard let binding = client.avatars.binding(of: pane) else { return nil }
    if let held = sessions[pane.paneId] { return held }
    let kit = AvatarVoiceKit.installed
    let made = AvatarPaneSession(
      paneId: pane.paneId, workspaceId: pane.workspaceId, host: AvatarClientHost(client),
      stage: kit.faces.folder(for: binding.avatarId).map { AvatarStageModel(folder: $0) },
      makeLoop: { [weak client] in
        let current = client?.avatars.binding(for: pane.workspaceId) ?? binding
        let voice = current.voice ?? client?.avatars.avatar(current.avatarId)?.voice
        return kit.makeLoop(binding: current, voice: voice)
      })
    sessions[pane.paneId] = made
    return made
  }

  func close(_ paneId: String) { sessions.removeValue(forKey: paneId)?.close() }
}

/// An avatar pane's way into the client it lives in.
@MainActor private final class AvatarClientHost: AvatarPaneHost {
  private weak var client: EngineClient?

  init(_ client: EngineClient) { self.client = client }

  func transcript(of paneId: String) -> [TranscriptMessage] {
    client?.agentPanes[paneId]?.messages ?? []
  }

  func activePrompt(of paneId: String) -> String? { client?.pane(paneId)?.agent?.activePromptId }

  func submit(_ text: String, to paneId: String) async throws {
    try await client?.sendPromptNow(paneId, text: text)
  }

  func cancelTurn(in paneId: String) { client?.cancelAgent(paneId) }

  func follow(_ paneId: String, viewer: AgentPaneViewer, _ following: Bool) {
    client?.agentPaneShown(viewer, paneId, following)
  }

  func refresh(_ paneId: String) async {
    do {
      try await client?.loadAgentConversation(paneId)
    } catch {
      ClientDiagnostics.reportOnce("avatar_refresh_failed", key: paneId, error: error)
    }
  }
}
