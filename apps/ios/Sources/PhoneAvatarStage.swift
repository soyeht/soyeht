import SoyehtClient
import SwiftUI

/// The avatar of a workspace on the phone and the iPad: the shared stage on the palette's canvas,
/// shown while the pane is.
struct PhoneAvatarStage: View {
  let session: AvatarPaneSession

  var body: some View {
    AvatarPaneStage(session: session, style: .standard, background: PhonePalette.canvas)
      .onAppear { session.setStageShown(true) }
      .onDisappear { session.setStageShown(false) }
  }
}
