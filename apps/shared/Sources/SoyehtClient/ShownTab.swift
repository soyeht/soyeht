/// The tab a strip has to keep in view: the one of the pane that shows, at its place among the
/// others. The strip scrolls to it whenever this changes: another tab shows, its tab comes after
/// the pane did, or a tab before it closes or moves. While it stays the same, a strip the person
/// scrolled is left where it is.
public struct ShownTab: Equatable, Sendable {
  public let id: String
  let index: Int

  /// Nil while the strip has no tab for the pane that shows.
  public init?(_ id: String?, in tabs: [String]) {
    guard let id, let index = tabs.firstIndex(of: id) else { return nil }
    (self.id, self.index) = (id, index)
  }
}
