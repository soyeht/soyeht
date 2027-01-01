import Foundation
import SoyehtProtocol

/// Reads the page a text view needs as the person scrolls it, one read at a time. The code pane
/// and the writing panes page through this one.
///
/// It keeps no page and no place of its own: `shown` says what the view has on screen, and is
/// asked only when a read could start. A page asked for from a text that left the screen
/// meanwhile is dropped by the client (`loadEditorViewport`).
@MainActor public final class EditorPager {
  /// The lines on screen, and the page they were drawn from.
  public struct Shown {
    fileprivate let visibleFrom: UInt32
    fileprivate let pageRead: UInt64
    fileprivate let start: UInt32?

    /// `view` is the one whose page the lines are of. Nil while it has none.
    public init?(visibleFrom: UInt32, visibleLines: UInt32, of view: EditorFileView) {
      guard let page = view.viewport else { return nil }
      self.visibleFrom = visibleFrom
      pageRead = view.pageRead
      let total = page.file.lineCount
      let asked = EditorViewportPaging.requestedStart(
        visibleFrom: visibleFrom, visibleLines: visibleLines,
        loadedFrom: page.fromLine, loadedTo: page.toLine, totalLines: total,
        askedLines: view.viewportRequestedLines)
      let added = visibleFrom.addingReportingOverflow(max(visibleLines, 1))
      let last = Swift.min(added.overflow ? .max : added.partialValue, total)
      let inView = visibleFrom >= page.fromLine && visibleFrom < page.toLine && last <= page.toLine
      // A page that would be cut short before the end of the view starts at the view instead,
      // when the page loaded does not hold it.
      start = asked.flatMap { candidate in
        guard let cutAt = view.cutAt, candidate < cutAt, cutAt < last else { return candidate }
        return !inView && visibleFrom != page.fromLine ? visibleFrom : nil
      }
    }
  }

  /// What the view has on screen, or nil while it is being drawn.
  public var shown: (() -> Shown?)?
  /// Takes the place of the read, with the first line of the page: the editor measurement answers
  /// from its own text.
  public var onRequest: ((UInt32) -> Void)?
  private weak var client: EngineClient?
  private var fileId = ""
  /// The first line of the page that is on its way, and how many were asked for.
  private(set) var asking: UInt32?
  private var asked: UInt64 = 0
  /// The page and the line of the last read that failed. The same is not asked again until
  /// another page is drawn or the view is scrolled, or the message of the failure, which draws
  /// the view, would ask for the next one.
  private var failed: (page: UInt64, line: UInt32)?

  public init() {}

  /// Starts anew for another file.
  public func follow(_ fileId: String, in client: EngineClient) {
    if self.fileId != fileId {
      (self.fileId, asking, failed) = (fileId, nil, nil)
      asked &+= 1
    }
    self.client = client
  }

  /// `page` is on screen. The view may ask for the next one.
  public func drew(_ page: FileReadResult) { if asking == page.fromLine { asking = nil } }

  /// The view was scrolled or drawn: reads the page it needs, if that is another one.
  public func needsPage() {
    guard asking == nil, let shown = shown?(), let start = shown.start else { return }
    if let onRequest {
      asking = start
      onRequest(start)
      return
    }
    guard let client, client.readsEditorPages(fileId), !hasFailed(shown) else { return }
    asking = start
    asked &+= 1
    let (request, fileId) = (asked, fileId)
    Task {
      do {
        try await client.loadEditorViewport(
          fileId: fileId, fromLine: start, scrolledOn: shown.pageRead)
      } catch {
        if asked == request { failed = (shown.pageRead, shown.visibleFrom) }
        client.reportEditorFailure(error, fileId: fileId)
      }
      guard asked == request else { return }
      asking = nil
      // A page drawn while this request waited its turn could not ask for the next one. The
      // client asks again only for a command that drew nothing, on the page it was dropped on.
      if let now = self.shown?(), now.pageRead != shown.pageRead { needsPage() }
    }
  }

  private func hasFailed(_ shown: Shown) -> Bool {
    failed.map { $0 == (shown.pageRead, shown.visibleFrom) } ?? false
  }
}
