import AppKit
import SoyehtClient
import SwiftUI

/// The avatar of a workspace on the Mac: the shared stage on a flat surface of the palette. It
/// only draws what the session gives it; the state of the conversation is the session's to set.
/// The stage stops while its window is covered or minimised, and a package that did not load says
/// so here, by its kind, in the palette's colours. A click on it stops the avatar speaking.
struct MacAvatarStage: View {
  let session: AvatarPaneSession
  let isVisible: Bool
  @State private var covered = false

  var body: some View {
    ZStack {
      if let model = session.stage {
        AvatarStageView(model: model, visible: !covered)
        if let text = model.failureText { caption(text) }
      } else {
        caption("This avatar has no picture on this device yet")
      }
    }
    .frame(maxWidth: .infinity)
    .frame(height: DesignTokens.Layout.avatarStageHeight)
    .background(MacTheme.canvas)
    .background(WindowCover(covered: $covered))
    .contentShape(Rectangle())
    .onTapGesture { session.interrupt() }
    .onChange(of: isVisible, initial: true) { _, shown in session.setStageShown(shown) }
    .accessibilityIdentifier("avatar-stage")
  }

  private func caption(_ text: String) -> some View {
    Text(verbatim: text)
      .font(MacTheme.ui(MacTheme.TypeScale.control))
      .foregroundStyle(MacTheme.secondary)
      .multilineTextAlignment(.center)
      .padding(MacTheme.Space.x8)
  }
}

/// Reports whether the window the view is in is covered by others or minimised.
private struct WindowCover: NSViewRepresentable {
  @Binding var covered: Bool

  func makeNSView(context: Context) -> CoverView {
    let view = CoverView()
    view.onChange = { covered = $0 }
    return view
  }

  func updateNSView(_ view: CoverView, context: Context) {
    view.onChange = { covered = $0 }
  }

  final class CoverView: NSView {
    var onChange: ((Bool) -> Void)?
    private var watching: [Task<Void, Never>] = []

    override func viewDidMoveToWindow() {
      for task in watching { task.cancel() }
      watching = []
      guard let window else { return }
      report(window)
      for name in [
        NSWindow.didChangeOcclusionStateNotification, NSWindow.didMiniaturizeNotification,
        NSWindow.didDeminiaturizeNotification,
      ] {
        watching.append(
          Task { @MainActor [weak self, weak window] in
            for await _ in NotificationCenter.default.notifications(named: name, object: window) {
              guard let window else { return }
              self?.report(window)
            }
          })
      }
    }

    private func report(_ window: NSWindow) {
      onChange?(window.isMiniaturized || !window.occlusionState.contains(.visible))
    }
  }
}
