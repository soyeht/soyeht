/// Keeps what draws a pane while SwiftUI builds the pane again at another place of its tree: a
/// zoom takes it out of its split and puts it back (ADR 0184). A view made anew would have
/// neither the caret, the scroll position nor the keyboard, and would do the last jump again.
///
/// It is kept only over that change: once no place of the tree draws the pane it is let go, so
/// the panes of a workspace that is not on screen cost nothing here.
@MainActor public final class PaneViewKeeper {
  private var kept: [String: (view: AnyObject, places: Int)] = [:]

  public init() {}

  /// The view of the pane for one more place of the tree, which says `left` when it goes.
  public func view<View: AnyObject>(for paneId: String, make: () -> View) -> View {
    let view = kept[paneId]?.view as? View ?? make()
    kept[paneId] = (view, (kept[paneId]?.places ?? 0) + 1)
    return view
  }

  /// A place of the tree that drew the pane is gone. The one that takes over is made in the same
  /// update, before or after this.
  public func left(_ paneId: String) {
    guard let places = kept[paneId]?.places else { return }
    kept[paneId]?.places = places - 1
    Task {
      if let places = kept[paneId]?.places, places <= 0 { kept[paneId] = nil }
    }
  }
}
