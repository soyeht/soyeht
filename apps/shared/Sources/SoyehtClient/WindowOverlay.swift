import SwiftUI

/// What the Mac's window draws inside itself for the person to answer or close (ADR 0225). A
/// sheet, an alert or a dialog is a window of the system's and comes on top of these.
public enum WindowOverlay: String, CaseIterable, Sendable {
  case editorPalette
  case needsYou
  /// The form of a new pane. It stands among the panes with nothing over them: the others are in
  /// view, and a click in one moves the keyboard there.
  case newPane
  case preferences
  case slideShow

  /// It covers the whole window.
  var coversWindow: Bool { self != .newPane }

  /// It opens with the keyboard in its search field, which is drawn a moment after the keys are its own.
  var startsInField: Bool { self == .editorPalette || self == .needsYou }

  /// The slide show turns its pages with plain keys, Escape among them, which it reads itself.
  var readsPlainKeys: Bool { self == .slideShow }
}

/// What a menu command, or the same command asked for in another way, does to the window. Whether
/// it acts is `PaneMenuAvailability.allows`.
public enum WindowCommand: Equatable, Sendable {
  /// Shows an overlay; the one that is up answers to its own command (Needs You closes, the
  /// palette changes what it searches).
  case showsOverlay(WindowOverlay)
  /// Asks for a sheet or an alert.
  case showsSheet
  /// Changes what is behind a cover: the place shown, the app bar, the editor.
  case changesWindow
  /// Shows a workspace destination when the engine in view offers it.
  case showsDestination(WorkspaceDestination)
}

/// The keyboard of the window, as the overlays move it. The Mac's is `OverlayKeyboardView`.
@MainActor public protocol OverlayKeyboard: AnyObject {
  /// `overlay` is up: no pane keeps the keyboard, from this call on.
  func overlayOpened(_ overlay: WindowOverlay)
  /// It is gone. `returning` gives the keyboard back to what had it. Where that cannot be, the pane
  /// chosen in the overlay has it.
  func overlayClosed(_ overlay: WindowOverlay, returning: Bool, choosing paneId: String?)
  /// A pane asked for a field of its own that is not drawn yet: the keys wait for it a while.
  func fieldComing()
  /// The window asked for a sheet, or waits for one no more. No key reaches it while it waits.
  func sheetAsked()
  /// The pane with the keyboard is closing: a key is not for it any more, and for nobody else.
  func paneCloses()
  /// The engine refused to close it. It has the keyboard back while it is the one the person sees.
  func paneStays(selected: Bool)
  /// It is closed. The keyboard is held for it no more.
  func paneGone()
  /// What drew it is out of the window, a moment later.
  func overlayLeft(_ overlay: WindowOverlay)
  /// The menu of a pane is up and has the keys.
  func paneMenuOpened()
  /// The menu of a pane is gone. The form of a new one has the keys again, unless a pane has them.
  func paneMenuClosed()
}

extension View {
  /// For a pane's composer: a dictation under way stops when the panes no longer take keys, without
  /// inserting what it heard, as when its pane goes away.
  func endsDictationUnderCover(_ dictation: DictationController) -> some View {
    modifier(DictationUnderCover(dictation: dictation))
  }
}

private struct DictationUnderCover: ViewModifier {
  let dictation: DictationController
  /// Only the Mac's window has one.
  @Environment(PaneMenuAvailability.self) private var menu: PaneMenuAvailability?

  func body(content: Content) -> some View {
    content
      .onChange(of: menu?.panesTakeKeys == false) { _, covered in
        if covered { dictation.cancel() }
      }
      .onDisappear { dictation.cancel() }
  }
}
