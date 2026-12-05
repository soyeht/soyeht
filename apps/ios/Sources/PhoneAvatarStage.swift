import SoyehtClient
import SwiftUI

/// The avatar of a workspace on the phone and the iPad: the shared stage on a flat surface of the
/// palette. It only draws what the session gives it; the state of the conversation is the
/// session's to set. A package that did not load says so here, by its kind, in the palette's
/// colours. A tap on it stops the avatar speaking.
struct PhoneAvatarStage: View {
  let session: AvatarPaneSession

  var body: some View {
    ZStack {
      if let model = session.stage {
        AvatarStageView(model: model)
        if let text = model.failureText { caption(text) }
      } else {
        caption("This avatar has no picture on this device yet")
      }
    }
    .frame(maxWidth: .infinity)
    .frame(height: DesignTokens.Layout.avatarStageHeight)
    .background(PhonePalette.canvas)
    .contentShape(Rectangle())
    .onTapGesture { session.interrupt() }
    .onAppear { session.setStageShown(true) }
    .onDisappear { session.setStageShown(false) }
    .accessibilityIdentifier("avatar-stage")
  }

  private func caption(_ text: String) -> some View {
    Text(verbatim: text)
      .font(.footnote)
      .foregroundStyle(PhonePalette.secondary)
      .multilineTextAlignment(.center)
      .padding(DesignTokens.Space.x8)
  }
}
