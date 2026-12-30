import SoyehtProtocol

/// Where the page a writing pane holds lies in the whole document, in points. The lines that are
/// not loaded have no height of their own: each counts as the average line of a page that was
/// measured. The scroll bar is that of the document, and moves when another page is measured.
struct WritingPageGeometry: Equatable {
  private(set) var firstLine: UInt32 = 0
  private(set) var pageLines: UInt32 = 0
  private(set) var totalLines: UInt32 = 0
  private(set) var lineHeight = 0.0
  /// The height of the view that holds the page, as it is laid out now.
  var pageHeight = 0.0
  private(set) var fileId: String?
  private var measuredFrom: UInt32?
  private var measuredLines: UInt32 = 0

  var above: Double { Double(firstLine) * lineHeight }
  var below: Double { Double(totalLines - min(totalLines, pageEnd)) * lineHeight }
  var height: Double { above + pageHeight + below }
  private var pageEnd: UInt32 { firstLine &+ pageLines }

  /// Takes the place of `page`. Whether its average has to be measured: a page read again after
  /// a key keeps the one it had, so that the scroll bar stays while the person types.
  mutating func place(_ page: FileReadResult) -> Bool {
    if fileId != page.file.fileId {
      fileId = page.file.fileId
      (measuredFrom, measuredLines, lineHeight) = (nil, 0, 0)
    }
    (firstLine, pageLines) = (page.fromLine, page.toLine - min(page.toLine, page.fromLine))
    totalLines = page.file.lineCount
    return firstLine != measuredFrom || pageLines / 2 > measuredLines
  }

  /// The text of the page is `height` high.
  mutating func measure(height: Double) {
    guard pageLines > 0, height > 0 else { return }
    lineHeight = height / Double(pageLines)
    (measuredFrom, measuredLines) = (firstLine, pageLines)
  }

  /// The line at `height`, outside the page.
  func line(at height: Double) -> UInt32 {
    guard lineHeight > 0, height > 0 else { return 0 }
    let line =
      height < above
      ? height / lineHeight
      : Double(pageEnd) + max(0, height - above - pageHeight) / lineHeight
    return min(UInt32(min(line, Double(UInt32.max))), max(totalLines, 1) - 1)
  }

  /// Where `line`, outside the page, begins.
  func top(of line: UInt32) -> Double {
    line < firstLine
      ? Double(line) * lineHeight
      : above + pageHeight + Double(line - min(line, pageEnd)) * lineHeight
  }
}
