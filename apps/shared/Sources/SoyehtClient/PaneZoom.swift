/// The zoom of a window's panes (`contracts/vectors/pane-zoom.json`, ADR 0184): while it is on, the
/// pane that has the focus is drawn alone at the size of the stage, and the others keep running
/// undrawn. It follows the focus, and ends when nothing has the focus, when a pane is opened, when
/// the workspace changes and on Escape unless the keyboard needs Escape.
public struct PaneZoom: Equatable, Sendable {
  public private(set) var isZoomed = false

  public init() {}

  /// The zoom key: turns it on for the focused pane, or off. Nothing is zoomed without a pane.
  public mutating func toggle(focused: String?) {
    isZoomed = !isZoomed && focused != nil
  }

  /// Escape ends the zoom unless a terminal, a text field or a page has the keyboard and needs it.
  /// Returns whether the key ended the zoom, so the caller keeps it from going further.
  @discardableResult
  public mutating func escape(keyboardOwnsIt: Bool) -> Bool {
    guard isZoomed, !keyboardOwnsIt else { return false }
    isZoomed = false
    return true
  }

  /// The focus moved. The zoom follows it, and ends when there is none.
  public mutating func focusChanged(to focused: String?) {
    if focused == nil { isZoomed = false }
  }

  /// A pane was opened, or the workspace or the place changed.
  public mutating func leave() { isZoomed = false }

  /// The pane drawn alone, if any.
  public func shown(focused: String?) -> String? { isZoomed ? focused : nil }
}
