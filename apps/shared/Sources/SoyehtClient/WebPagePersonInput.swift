#if os(macOS)
  import AppKit

  /// Whether a person's click, scroll or key is input in one web page (contract 11, section 5).
  ///
  /// Every web pane watches the application's events, and the pages stacked in a tab group lie on
  /// the same frame, so a page takes an event only when it is on screen and the event is its own:
  /// a click or a scroll that lands on it, a key while it holds the keyboard with some of it still
  /// uncovered. A hidden or covered page takes nothing.
  public enum WebPagePersonInput {
    /// Where a page is asked whether it is covered, as fractions of its visible area: the middle
    /// and a point towards each corner, so that a badge or a tray over one part leaves it in use.
    private static let probes: [CGPoint] = [
      CGPoint(x: 0.5, y: 0.5), CGPoint(x: 0.25, y: 0.25), CGPoint(x: 0.75, y: 0.25),
      CGPoint(x: 0.25, y: 0.75), CGPoint(x: 0.75, y: 0.75),
    ]

    @MainActor public static func takes(_ event: NSEvent, page: NSView, onScreen: Bool) -> Bool {
      guard onScreen, let window = page.window, event.window === window else { return false }
      guard event.type == .keyDown else {
        return lands(event.locationInWindow, on: page, in: window)
      }
      guard let holder = window.firstResponder as? NSView, holder.isDescendant(of: page)
      else { return false }
      let area = page.visibleRect.intersection(page.bounds)
      guard !area.isEmpty else { return false }
      return probes.contains { probe in
        let point = CGPoint(
          x: area.minX + area.width * probe.x, y: area.minY + area.height * probe.y)
        return lands(page.convert(point, to: nil), on: page, in: window)
      }
    }

    /// Whether the point of the window reaches the page: not a view drawn over it.
    @MainActor private static func lands(
      _ point: CGPoint, on page: NSView, in window: NSWindow
    ) -> Bool {
      window.contentView?.superview?.hitTest(point)?.isDescendant(of: page) == true
    }
  }
#endif
