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
    if let held = sessions[pane.paneId] {
      if held.avatarId == binding.avatarId { return held }
      // The workspace has another avatar now: the old one's voice and face are not the pane's.
      close(pane.paneId)
    }
    let kit = AvatarVoiceKit.installed
    let made = AvatarPaneSession(
      paneId: pane.paneId, workspaceId: pane.workspaceId, avatarId: binding.avatarId,
      host: AvatarClientHost(client),
      stage: client.avatarPackages.drawnFaces?.folder(for: binding.avatarId).map {
        AvatarStageModel(folder: $0)
      },
      makeLoop: { [weak client] in
        let current = client?.avatars.binding(for: pane.workspaceId) ?? binding
        let voice = current.voice ?? client?.avatars.avatar(current.avatarId)?.voice
        return kit.makeLoop(binding: current, voice: voice)
      },
      updateLoop: { [weak client] loop in
        let current = client?.avatars.binding(for: pane.workspaceId) ?? binding
        let voice = current.voice ?? client?.avatars.avatar(current.avatarId)?.voice
        kit.configure(loop, binding: current, voice: voice)
      })
    sessions[pane.paneId] = made
    return made
  }

  /// A package was kept for `avatarId`: the panes that draw it draw this one. A face that was
  /// drawn is not drawn again from the package it had.
  func packageKept(for avatarId: String, in client: EngineClient) {
    let faces = client.avatarPackages.drawnFaces
    for session in sessions.values where session.avatarId == avatarId {
      session.replaceStage(faces?.folder(for: avatarId).map { AvatarStageModel(folder: $0) })
    }
  }

  func close(_ paneId: String) { sessions.removeValue(forKey: paneId)?.close() }

  /// Closes the sessions of panes that are no longer their workspace's avatar pane, or that have
  /// another avatar: the person's voice does not outlive the avatar it was talking to. Called
  /// when the avatars or a pane change.
  func settle(in client: EngineClient) {
    for (paneId, session) in sessions {
      let binding = client.pane(paneId).flatMap { client.avatars.binding(of: $0) }
      if binding?.avatarId != session.avatarId { close(paneId) }
    }
  }
}

/// An avatar pane's way into the client it lives in.
@MainActor final class AvatarClientHost: AvatarPaneHost {
  private(set) weak var client: EngineClient?

  init(_ client: EngineClient) { self.client = client }

  func transcript(of paneId: String) -> [TranscriptMessage] {
    client?.agentPanes[paneId]?.messages ?? []
  }

  func activePrompt(of paneId: String) -> String? { client?.pane(paneId)?.agent?.activePromptId }

  func readEpoch(of paneId: String) -> AvatarReadEpoch {
    client?.agentReadEpoch(of: paneId) ?? AvatarReadEpoch()
  }

  func submit(_ text: String, to paneId: String) async throws -> String? {
    guard let client else { return nil }
    let promptId = try await client.deliverPrompt(paneId, text: text, attachments: [])
    // The engine has the words: the read that shows them is not waited for, nor is it a refusal.
    Task {
      do { try await client.loadAgentPane(paneId, replacing: false) } catch {
        ClientDiagnostics.reportOnce("avatar_refresh_failed", key: paneId, error: error)
      }
    }
    return promptId
  }

  func removeQueued(_ promptId: String, in paneId: String) async -> Bool {
    do {
      try await client?.takeOutQueuedPrompt(paneId, promptId: promptId)
      return client != nil
    } catch {
      client?.tell(error)
      return false
    }
  }

  func cancelTurn(in paneId: String) { client?.cancelAgent(paneId) }

  func faceCaption(of avatarId: String) -> String {
    if client?.avatarPackages.fetchFailed(for: avatarId) == true {
      return AvatarBuildText.fetchFailed
    }
    if client?.avatarPackages.isLocal == false,
      client?.avatars.avatar(avatarId)?.build?.state == AvatarPackageLibrary.ready
    {
      return AvatarBuildText.noPicture
    }
    return client?.avatars.faceCaption(for: avatarId) ?? AvatarBuildText.noPicture
  }

  func canRetryFace(of avatarId: String) -> Bool {
    client?.avatarPackages.fetchFailed(for: avatarId) == true
  }

  func retryFace(of avatarId: String) { client?.avatarPackages.retry(avatarId) }

  func voiceSettings(for paneId: String) -> AvatarVoiceSettings? {
    guard let pane = client?.pane(paneId), let binding = client?.avatars.binding(of: pane) else {
      return nil
    }
    let voice = binding.voice ?? client?.avatars.avatar(binding.avatarId)?.voice
    return AvatarVoiceSettings(hearing: binding.hearing, voice: voice)
  }

  func follow(_ paneId: String, viewer: AgentPaneViewer, _ following: Bool) {
    client?.agentPaneShown(viewer, paneId, following)
  }

  func refresh(_ paneId: String) async -> Bool {
    do {
      try await client?.loadAgentConversation(paneId)
      return client != nil
    } catch {
      ClientDiagnostics.reportOnce("avatar_refresh_failed", key: paneId, error: error)
      return false
    }
  }
}
