import SoyehtClient
import SwiftUI

/// The avatar of a workspace on the phone and the iPad: the shared stage on the palette's canvas,
/// shown while the pane is.
struct PhoneAvatarStage: View {
  let session: AvatarPaneSession
  @State private var viewer = UUID()
  @State private var shownSession: AvatarPaneSession?

  var body: some View {
    AvatarPaneStage(session: session, style: .standard, background: PhonePalette.canvas)
      .onAppear { show(session) }
      .onChange(of: ObjectIdentifier(session)) { _, _ in
        if shownSession != nil { show(session) }
      }
      .onDisappear {
        shownSession?.setStageShown(false, viewer: viewer)
        shownSession = nil
      }
  }

  private func show(_ next: AvatarPaneSession) {
    if let previous = shownSession, previous !== next {
      previous.setStageShown(false, viewer: viewer)
    }
    shownSession = next
    next.setStageShown(true, viewer: viewer)
  }
}
