import AppKit
import SoyehtClient
import SwiftUI

/// The avatar of a workspace on the Mac: the shared stage on the palette's canvas, which stops
/// while its window is covered or minimised and is shown while its pane is.
struct MacAvatarStage: View {
  let session: AvatarPaneSession
  let isVisible: Bool
  /// The height of the pane's body: the stage shrinks when the pane is short.
  let bodyHeight: CGFloat
  @State private var covered = false

  var body: some View {
    AvatarPaneStage(
      session: session, style: MacTheme.agentConversation, background: MacTheme.canvas,
      visible: !covered, bodyHeight: bodyHeight
    )
    .background(WindowCover(covered: $covered))
    .onChange(of: isVisible, initial: true) { _, shown in session.setStageShown(shown) }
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
