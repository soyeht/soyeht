import SoyehtClient
import SwiftUI

/// The avatar of a workspace on the phone and the iPad: the shared screen in a sheet, which the
/// workspace's menu and the avatar pane's settings button open.
struct PhoneAvatarSettingsSheet: View {
  let client: EngineClient
  let workspaceId: String
  let close: () -> Void

  var body: some View {
    AvatarSettingsSheet(client: client, workspaceId: workspaceId, style: .standard, close: close)
      .presentationDetents([.large])
      .tint(PhonePalette.accent)
  }
}
