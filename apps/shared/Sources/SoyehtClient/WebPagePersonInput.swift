#if os(macOS)
  import AppKit

  /// Whether a person's click, scroll or key is input in one web page (contract 11, section 5).
  ///
  /// Every web pane watches the application's events, and the pages stacked in a tab group lie on
  /// the same frame, so one event must be one page's at most. A click or a scroll is the page's
  /// that is on screen under it. A key goes to what holds the keyboard, drawn or not, so it is the
  /// page's whenever the page holds it, and a page that leaves the screen gives the keyboard up.
  public enum WebPagePersonInput {
    @MainActor public static func takes(_ event: NSEvent, page: NSView, onScreen: Bool) -> Bool {
      guard let window = page.window, event.window === window else { return false }
      guard event.type != .keyDown else { return holdsKeyboard(page, in: window) }
      return onScreen
        && window.contentView?.superview?.hitTest(event.locationInWindow)?
          .isDescendant(of: page) == true
    }

    /// Takes the keyboard from a page that left the screen, so that what is typed next does not
    /// reach it. A keyboard held elsewhere stays there.
    @MainActor public static func releaseKeyboard(of page: NSView) {
      guard let window = page.window, holdsKeyboard(page, in: window) else { return }
      window.makeFirstResponder(nil)
    }

    @MainActor private static func holdsKeyboard(_ page: NSView, in window: NSWindow) -> Bool {
      (window.firstResponder as? NSView)?.isDescendant(of: page) == true
    }
  }
#endif
