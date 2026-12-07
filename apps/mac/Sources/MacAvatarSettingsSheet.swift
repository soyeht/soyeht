import SoyehtClient
import SwiftUI

/// The avatar of a workspace: which one it has, what it thinks with, how it hears and speaks, its
/// name and its persona (ADR 0166 section 3). The screen is `AvatarSettingsScreen`; this is the
/// sheet around it.
private struct MacAvatarSettingsSheet: View {
  let close: () -> Void
  @State private var model: AvatarSettingsModel

  init(client: EngineClient, workspaceId: String, close: @escaping () -> Void) {
    self.close = close
    _model = State(initialValue: AvatarSettingsModel(client: client, workspaceId: workspaceId))
  }

  var body: some View {
    AvatarSettingsScreen(model: model, style: MacTheme.agentConversation, close: close)
      .macSheetSurface(.avatarSettings)
      .interactiveDismissDisabled(model.hasChanges)
  }
}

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
      .sheet(isPresented: Binding(get: { workspaceId != nil }, set: { if !$0 { workspaceId = nil } })) {
        if let workspaceId {
          MacAvatarSettingsSheet(client: client, workspaceId: workspaceId) {
            self.workspaceId = nil
          }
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
