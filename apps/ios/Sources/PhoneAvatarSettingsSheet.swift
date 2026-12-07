import SoyehtClient
import SwiftUI

/// The avatar of a workspace on the phone and the iPad: the shared screen in a sheet, which the
/// workspace's menu and the avatar pane's settings button open.
struct PhoneAvatarSettingsSheet: View {
  let close: () -> Void
  @State private var model: AvatarSettingsModel

  init(client: EngineClient, workspaceId: String, close: @escaping () -> Void) {
    self.close = close
    _model = State(initialValue: AvatarSettingsModel(client: client, workspaceId: workspaceId))
  }

  var body: some View {
    AvatarSettingsScreen(model: model, style: .standard, close: close)
      .presentationDetents([.large])
      .interactiveDismissDisabled(model.hasChanges)
      .tint(PhonePalette.accent)
  }
}
