import SoyehtClient
import SwiftUI

private struct MacAvatarSettingsHost: ViewModifier {
  let client: EngineClient
  let selectedWorkspaceId: String?
  @State private var workspaceId: String?

  func body(content: Content) -> some View {
    content
      .onReceive(NotificationCenter.default.publisher(for: .showSoyehtAvatarSettings)) { note in
        guard client.engineOffers(.avatars) else { return }
        workspaceId = note.object as? String ?? selectedWorkspaceId
      }
      .appSheet(
        isPresented: Binding(get: { workspaceId != nil }, set: { if !$0 { workspaceId = nil } })
      ) {
        if let workspaceId {
          AvatarSettingsSheet(
            client: client, workspaceId: workspaceId, style: MacTheme.agentConversation
          ) {
            self.workspaceId = nil
          }
          .macSheetSurface(.avatarSettings)
        }
      }
  }
}

extension View {
  /// Opens the avatar screen when the menu or an avatar pane asks for it.
  func avatarSettingsSheet(client: EngineClient, selectedWorkspaceId: String?) -> some View {
    modifier(MacAvatarSettingsHost(client: client, selectedWorkspaceId: selectedWorkspaceId))
  }
}
