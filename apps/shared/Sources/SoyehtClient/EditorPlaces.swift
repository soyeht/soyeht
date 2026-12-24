import Foundation
import SoyehtProtocol

/// Where the person is in a file, in lines of the file: what a text view that is made anew cannot
/// know, though its page is still held (contract 09, item 9f).
public struct EditorPlace: Sendable {
  /// What is at the top of the visible part, in points.
  public struct Top: Equatable, Sendable {
    public let line: UInt32
    /// How far below the top of that line it is; less than zero in the space above the first one.
    let offset: Double
    /// How far the text is scrolled sideways.
    public let left: Double

    /// The place of a view scrolled `y` points down its text, whose page starts at `fromLine`.
    public init(
      y: Double, left: Double, in layout: EditorWrapLayout, fromLine: UInt32, lineHeight: Double
    ) {
      line = layout.logicalLine(atDocumentRow: Int(max(0, y) / lineHeight), fromLine: fromLine)
      offset = y - Double(layout.documentRow(ofLine: line, fromLine: fromLine)) * lineHeight
      self.left = left
    }

    /// How far down the text it is now. A line that takes fewer rows than it did ends there.
    public func y(in layout: EditorWrapLayout, fromLine: UInt32, lineHeight: Double) -> Double {
      let row = layout.documentRow(ofLine: line, fromLine: fromLine)
      let rows = layout.documentRow(ofLine: line + 1, fromLine: fromLine) - row
      return Double(row) * lineHeight + min(offset, Double(rows) * lineHeight)
    }
  }

  fileprivate(set) var selections: [SoyehtProtocol.TextRange] = []
  public fileprivate(set) var top: Top?
  /// The last jump that landed.
  fileprivate var landed: String?

  /// The first line that is selected or has a caret.
  public var firstSelectedLine: UInt32? { selections.map(\.start.line).min() }

  /// The selections in the text of `viewport`, each kept inside the file. Nil when the viewport
  /// does not hold them all.
  func ranges(in viewport: FileReadResult) -> [NSRange]? {
    var ranges: [NSRange] = []
    for selection in selections {
      guard let start = EditorViewportPaging.localOffset(selection.start, in: viewport),
        let end = EditorViewportPaging.localOffset(selection.end, in: viewport)
      else { return nil }
      let range = NSRange(location: start, length: max(0, end - start))
      // Several of them can end at one place when the file got shorter.
      if !ranges.contains(range) { ranges.append(range) }
    }
    return ranges.isEmpty ? nil : ranges
  }
}

/// The place of each editor and writing pane on this device. The engine has none of it: as with
/// the focus, what one device shows moves nothing on another. Not observed, since a scroll draws no
/// view.
///
/// There is one place for each pane, that of the file it showed last, and none once the pane is
/// closed: however many files were opened, there are no more places than panes.
@MainActor public final class EditorPlaces {
  private var places: [String: (fileId: String, place: EditorPlace)] = [:]
  private let isOpen: @MainActor (String) -> Bool

  /// `isOpen` says whether a pane has the file: a view can still tell its place while its pane
  /// closes.
  init(isOpen: @escaping @MainActor (String) -> Bool) { self.isOpen = isOpen }

  /// The place of a pane in its file; nil for a file the pane did not show before.
  public subscript(file: FileDocument) -> EditorPlace? {
    places[file.paneId].flatMap { $0.fileId == file.fileId ? $0.place : nil }
  }

  /// The text view has its selections at `ranges`, of which the first starts at `caret`; none
  /// while the text on screen does not hold the caret. `position` is the place of an offset.
  public func select(
    _ ranges: [NSRange], caret: TextPosition?, in file: FileDocument,
    position: @MainActor (Int) -> TextPosition?
  ) {
    guard let caret else { return }
    let selections =
      ranges.count > 1 || ranges.contains { $0.length > 0 }
      ? ranges.compactMap { range in
        position(range.location).flatMap { start in
          position(NSMaxRange(range)).map { TextRange(start: start, end: $0) }
        }
      } : [TextRange(start: caret, end: caret)]
    update(file) { $0.selections = selections }
  }

  public func scroll(to top: EditorPlace.Top, in file: FileDocument) {
    update(file) { $0.top = top }
  }

  /// `target` when it is a jump in `file` that has not landed in this pane: it goes before the
  /// place. One that has is not done again by a new view, for the person has moved on from there.
  public func jump(_ target: EditorNavigationTarget?, in file: FileDocument)
    -> EditorNavigationTarget?
  {
    guard let target, target.fileId == file.fileId, target.id != self[file]?.landed else {
      return nil
    }
    return target
  }

  public func land(_ target: EditorNavigationTarget, in file: FileDocument) {
    update(file) { $0.landed = target.id }
  }

  private func update(_ file: FileDocument, _ change: (inout EditorPlace) -> Void) {
    guard isOpen(file.fileId) else { return }
    var place = self[file] ?? EditorPlace()
    change(&place)
    places[file.paneId] = (file.fileId, place)
  }

  /// Lines moved in the file, whether a view shows it or not: one that does says so again.
  func move(_ file: FileDocument, by move: EditorLineMove) {
    guard self[file] != nil else { return }
    update(file) {
      $0.selections = $0.selections.map {
        TextRange(start: move.moved($0.start), end: move.moved($0.end))
      }
    }
  }

  func forget(_ paneId: String) { places[paneId] = nil }

  /// Forgets every pane but `panes`.
  func keep(only panes: Set<String>) { places = places.filter { panes.contains($0.key) } }
}
