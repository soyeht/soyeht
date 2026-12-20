import Foundation
import SoyehtProtocol

/// The rendered view of a terminal pane on the wire (contract 28): `EngineClient` asks the engine
/// for the pages while a view shows the pane, and `RenderedViewReplica` keeps them.
extension EngineClient {
  /// How often a read that was told to start over may do so before it gives the view up for this
  /// round (the beat reads again): a view the engine starts anew at every read is not read in a
  /// loop.
  private static let renderedViewRestarts = 3

  /// A view shows the rendered view of the terminal pane `paneId`. The first view of a pane starts
  /// the reading; `owner` is the view (or its model), which `hideRenderedView` names again.
  public func showRenderedView(_ paneId: String, owner: AnyObject) {
    guard renderedViews.attach(owner, paneId: paneId) else { return }
    startRenderedViewReading(paneId)
  }

  /// The view of `paneId` stopped showing it. The last one to go ends the reading: the engine
  /// stops following the record by itself, and the client holds nothing of the view.
  public func hideRenderedView(_ paneId: String, owner: AnyObject) {
    _ = renderedViews.detach(owner, paneId: paneId)
  }

  func applyRenderedViewEvent(_ params: JsonValue) throws {
    let event = try params.decoded(PaneViewChangedEvent.self)
    if renderedViews.noteChange(event) { readRenderedView(event.paneId) }
  }

  /// After a connection is made: every view that is shown is read again, from its own cursor (an
  /// engine that started over says so with a new epoch).
  func resumeRenderedViews() {
    for paneId in renderedViews.shownPaneIds { startRenderedViewReading(paneId) }
  }

  private func startRenderedViewReading(_ paneId: String) {
    renderedViews.startBeat(paneId) { [weak self] in self?.readRenderedView(paneId) }
    readRenderedView(paneId)
  }

  /// Reads the view of `paneId` after what it holds. Reads of one pane do not pile up: one runs
  /// and one more waits for it (`ReadFlights`).
  private func readRenderedView(_ paneId: String) {
    guard connected, renderedViews.isShown(paneId) else { return }
    readFlights.run("\(RequestMethod.paneViewRead.rawValue):\(paneId)") { [self] in
      do {
        try await loadRenderedView(paneId)
      } catch is CancellationError {
      } catch {
        // The view says it could not be read; nothing nobody asked for becomes an alert, and the
        // beat asks again.
        if !absorbMissingPane(paneId, error) {
          if Self.isRefused(error) {
            renderedViews.noteRefused(paneId)
          } else {
            renderedViews.noteFailure(of: paneId)
          }
          ClientDiagnostics.reportOnce(
            "rendered_view_read_failed", key: paneId, error: error)
        }
      }
    }
  }

  /// The engine answers a pane that is not a terminal pane, or not a pane, with `invalid_params`.
  private static func isRefused(_ error: Error) -> Bool {
    guard case ClientFailure.remote(let kind, _, _) = error else { return false }
    return kind == ErrorKind.invalid_params.rawValue
  }

  /// Reads pages until the view holds what the engine did.
  private func loadRenderedView(_ paneId: String) async throws {
    var restarts = 0
    while let params = renderedViews.nextRead(of: paneId) {
      let page = try await request(.paneViewRead, .encoded(params)).decoded(PaneViewPage.self)
      guard page.paneId == paneId else { throw ClientFailure.invalidFrame }
      switch try renderedViews.apply(page, answering: params) {
      case .more: continue
      case .restart, .stale:
        restarts += 1
        if restarts > Self.renderedViewRestarts { return }
      case .done, .dropped: return
      }
    }
  }
}
