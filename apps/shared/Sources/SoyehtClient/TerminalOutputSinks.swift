import Foundation

/// Where terminal bytes go: the one sink of the pane shown alone, and the sink each surface
/// claimed for its pane. An owner stamps every claim, so a late teardown of a replaced surface
/// cannot clear the sink that replaced it.
@MainActor
final class TerminalOutputSinks {
  private struct Target {
    var owner: ObjectIdentifier
    var sink: (Data, Bool) -> Void
    var sizes: Sizes?
  }

  /// Told, between the bytes of a replay, the size the ones that follow were written at, and nil
  /// when the replay is over (`TerminalHistory`).
  typealias Sizes = (TerminalGrid?) -> Void

  private var selectedSink: ((Data, Bool) -> Void)?
  private var selectedSizes: Sizes?
  private var selectedOwner: ObjectIdentifier?
  private var targets: [String: Target] = [:]

  var count: Int { targets.count }

  /// Whether a surface claimed the pane's output.
  func hasSink(_ paneId: String) -> Bool { targets[paneId] != nil }

  /// The sink of the pane shown alone, with no owner: a direct assignment by the app.
  var selected: ((Data, Bool) -> Void)? {
    get { selectedSink }
    set {
      selectedOwner = nil
      selectedSizes = nil
      selectedSink = newValue
    }
  }

  func claimSelected(
    owner: AnyObject, sizes: Sizes?, sink: @escaping (Data, Bool) -> Void
  ) {
    selectedOwner = ObjectIdentifier(owner)
    selectedSizes = sizes
    selectedSink = sink
  }

  func releaseSelected(owner: AnyObject) {
    guard selectedOwner == ObjectIdentifier(owner) else { return }
    selectedOwner = nil
    selectedSizes = nil
    selectedSink = nil
  }

  func claim(
    paneId: String, owner: AnyObject, sizes: Sizes?, sink: @escaping (Data, Bool) -> Void
  ) {
    targets[paneId] = Target(owner: ObjectIdentifier(owner), sink: sink, sizes: sizes)
  }

  func written(at grid: TerminalGrid?, paneId: String, selectedPaneId: String?) {
    targets[paneId]?.sizes?(grid)
    if paneId == selectedPaneId { selectedSizes?(grid) }
  }

  /// Whether `owner` held the pane's sink, which is now released.
  func release(paneId: String, owner: AnyObject) -> Bool {
    guard targets[paneId]?.owner == ObjectIdentifier(owner) else { return false }
    return targets.removeValue(forKey: paneId) != nil
  }

  func remove(_ paneId: String) { targets.removeValue(forKey: paneId) }

  func retainOnly(_ paneIds: Set<String>) { targets = targets.filter { paneIds.contains($0.key) } }

  /// Returns whether a sink took the bytes. Bytes with no sink are dropped, and the caller must
  /// know, because the surface that claims the pane later starts empty.
  @discardableResult
  func deliver(to paneId: String, bytes: Data, reset: Bool, selectedPaneId: String?) -> Bool {
    var taken = false
    if let target = targets[paneId] {
      target.sink(bytes, reset)
      taken = true
    }
    if paneId == selectedPaneId, let selectedSink {
      selectedSink(bytes, reset)
      taken = true
    }
    return taken
  }
}
