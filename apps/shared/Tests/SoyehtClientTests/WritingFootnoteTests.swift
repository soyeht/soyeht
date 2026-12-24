#if os(macOS)
  import AppKit
  import SwiftUI
  import Testing

  @testable import SoyehtClient

  /// At the least width a pane can have: the line has the room its rows need, however little it is
  /// offered, and one row keeps the height it had.
  @MainActor @Test func theLineUnderAPageIsNotCutInTheNarrowestPane() {
    let metrics = WritingChromeMetrics.standard
    let width = PaneLayoutContentMetrics.presentationStage.width
    let font = NSFont.systemFont(ofSize: metrics.headerFontPointSize)
    func height(_ words: String) -> Double {
      let line = Text(words).font(Font(font)).writingFootnote(height: .constant(0))
      return NSHostingController(rootView: line)
        .sizeThatFits(in: CGSize(width: width, height: metrics.headerHeight)).height
    }
    let part = "Lines 98,000 to 100,000 of 100,000"
    #expect(height(part) == metrics.headerHeight)
    let limits = WritingDisplayText.pastLimits(.screenplay, isOpen: true)
    let rows = NSAttributedString(string: "\(part). \(limits)", attributes: [.font: font])
      .boundingRect(
        with: CGSize(width: width, height: .greatestFiniteMagnitude),
        options: .usesLineFragmentOrigin)
    #expect(rows.height > metrics.headerHeight, "it does not fit the height of one row")
    #expect(height("\(part). \(limits)") >= rows.height)
  }
#endif
