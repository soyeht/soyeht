#if os(macOS)
  import AppKit

  /// Whether a person's click, scroll or key is input in one web page (contract 11, section 5).
  ///
  /// Every web pane watches the application's events, and the pages stacked in a tab group lie on
  /// the same frame, so one event must be one page's at most. A click or a scroll is the page's
  /// that is on screen under it. A key goes to what holds the keyboard, drawn or not, so it is the
  /// page's whenever the page holds it, and a page that leaves the screen gives the keyboard up.
  public enum WebPagePersonInput {
    /// The events a web pane watches: a press, a key, a scroll and the trackpad's gestures, which
    /// zoom the page or move it back and forward.
    @MainActor public static let watched: NSEvent.EventTypeMask = [
      .leftMouseDown, .rightMouseDown, .otherMouseDown, .keyDown, .scrollWheel, .magnify,
      .smartMagnify, .swipe,
    ]

    /// The menu items that change what holds the keyboard, or open what types into it. Chosen in
    /// the menu bar they are no event of the window. Undo and Redo are not here: the app's own
    /// menu items send them, and carry an action of their own.
    @MainActor private static let edits: Set<Selector> = [
      #selector(NSText.paste(_:)), #selector(NSTextView.pasteAsPlainText(_:)),
      #selector(NSText.cut(_:)), #selector(NSText.delete(_:)),
      #selector(NSApplication.orderFrontCharacterPalette(_:)), Selector(("startDictation:")),
    ]

    @MainActor public static func takes(_ event: NSEvent, page: NSView, onScreen: Bool) -> Bool {
      guard let window = page.window, event.window === window else { return false }
      guard event.type != .keyDown else { return holdsKeyboard(page, in: window) }
      return onScreen
        && window.contentView?.superview?.hitTest(event.locationInWindow)?
          .isDescendant(of: page) == true
    }

    /// Whether a menu item with `action` is the person's input in `page`: one that edits, while
    /// the page holds the keyboard of the window the person is in.
    @MainActor public static func takes(
      menuAction action: Selector?, page: NSView, keyWindow: NSWindow?
    ) -> Bool {
      guard let action, edits.contains(action), let window = page.window, window === keyWindow
      else { return false }
      return holdsKeyboard(page, in: window)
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
