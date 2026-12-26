import Foundation
import SoyehtProtocol
import SoyehtWatchRelay

/// What the relay asks of the engine client, on top of what an avatar pane does.
extension AvatarClientHost: WatchRelayHost {
  var engine: WatchEngineStatus { client?.connected == true ? .online : .offline }

  func avatarWorkspaces() -> [WatchRelayWorkspace] {
    guard let client else { return [] }
    return client.workspaces.compactMap { workspace in
      client.avatars.binding(for: workspace.workspaceId).map {
        WatchRelayWorkspace(
          workspaceId: workspace.workspaceId, name: workspace.name, avatarId: $0.avatarId,
          faceVersion: client.avatarPackages.faceVersion(for: $0.avatarId))
      }
    }
  }

  func session(forWorkspace workspaceId: String) -> AvatarPaneSession? {
    guard let client,
      let pane = client.panes(in: workspaceId).first(where: {
        client.avatars.binding(of: $0) != nil
      })
    else { return nil }
    return client.avatarPanes.session(for: pane, in: client)
  }

  func permission(of paneId: String) -> PermissionRequest? {
    client?.agentPanes[paneId]?.permission
  }

  func answerPermission(paneId: String, requestId: String, optionId: String) async throws {
    try await client?.answerPermission(paneId: paneId, requestId: requestId, optionId: optionId)
  }
}
