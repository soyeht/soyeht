import AppKit
import SoyehtClient
import SwiftUI

/// The avatar of a workspace on the Mac: the shared stage on the palette's canvas, told when its
/// window is covered or minimised, when the app is hidden or not the active one, and when its pane
/// is shown.
struct MacAvatarStage: View {
  let session: AvatarPaneSession
  let isVisible: Bool
  @State private var window = WindowSight()
  @State private var viewer = UUID()
  @State private var shownSession: AvatarPaneSession?

  var body: some View {
    AvatarPaneStage(
      session: session, style: MacTheme.agentConversation, background: MacTheme.canvas,
      visible: isVisible && !window.covered, appActive: window.appActive, docked: true
    )
    .background(WindowSightReader(sight: $window))
    .onChange(of: isVisible, initial: true) { _, shown in syncShown(shown) }
    .onChange(of: ObjectIdentifier(session)) { _, _ in syncShown(isVisible) }
    .onDisappear { syncShown(false) }
  }

  private func syncShown(_ shown: Bool) {
    if let previous = shownSession, previous !== session {
      previous.setStageShown(false, viewer: viewer)
    }
    shownSession = shown ? session : nil
    session.setStageShown(shown, viewer: viewer)
  }
}

/// What the window a view is in, and the app, know of whether somebody sees it.
private struct WindowSight: Equatable {
  /// Covered by others or minimised, or the app is hidden.
  var covered = false
  var appActive = true
}

private struct WindowSightReader: NSViewRepresentable {
  @Binding var sight: WindowSight

  func makeNSView(context: Context) -> SightView {
    let view = SightView()
    view.onChange = { sight = $0 }
    return view
  }

  func updateNSView(_ view: SightView, context: Context) {
    view.onChange = { sight = $0 }
  }

  final class SightView: NSView {
    var onChange: ((WindowSight) -> Void)?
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
        watch(name, from: window, in: window)
      }
      for name in [
        NSApplication.didHideNotification, NSApplication.didUnhideNotification,
        NSApplication.didBecomeActiveNotification, NSApplication.didResignActiveNotification,
      ] {
        watch(name, from: NSApp, in: window)
      }
    }

    private func watch(_ name: Notification.Name, from object: NSResponder, in window: NSWindow) {
      watching.append(
        Task { @MainActor [weak self, weak window, weak object] in
          for await _ in NotificationCenter.default.notifications(named: name, object: object) {
            guard let window else { return }
            self?.report(window)
          }
        })
    }

    private func report(_ window: NSWindow) {
      onChange?(
        WindowSight(
          covered: NSApp.isHidden || window.isMiniaturized
            || !window.occlusionState.contains(.visible),
          appActive: NSApp.isActive))
    }
  }
}
