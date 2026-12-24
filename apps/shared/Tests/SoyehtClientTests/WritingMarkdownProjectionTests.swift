import Foundation
import Testing

@testable import SoyehtClient

@Test func writingProjectionKeepsUtf16CoordinatesWhileHidingInactiveSyntax() {
  let source = "# Dawn\nA **bright** 😀 day\n> quiet"
  let projection = WritingMarkdownProjection.render(source: source, activeLine: 1)

  #expect(projection.text.utf16.count == source.utf16.count)
  #expect(projection.lines.map(\.kind) == [.heading(level: 1), .paragraph, .quote])
  #expect(projection.lines.filter(\.rawSyntax).map(\.line) == [1])
  #expect(!projection.text.hasPrefix("#"))
  #expect(projection.text.contains("**bright**"))
  #expect(projection.text.contains("│ quiet"))
}

@Test func writingProjectionRendersRichBlocksAndExposesOnlyTheActiveLineMarkup() {
  let source = """
    ## Heading
      - nested **item**
      12. ordered item
    | Name | Value |
    | --- | --- |
    | one | two |
    | three | four |
    ```swift
    let value = 1
    ```
    ![cover](cover.png)
    """
  let projection = WritingMarkdownProjection.render(source: source, firstLine: 10, activeLine: 18)

  #expect(
    projection.lines.map(\.kind) == [
      .heading(level: 2), .listItem(depth: 1, ordered: false),
      .listItem(depth: 1, ordered: true), .table, .table, .table, .table, .codeFence, .code,
      .codeFence, .image,
    ])
  #expect(projection.lines.filter(\.rawSyntax).map(\.line) == [18])
  #expect(projection.text.contains("• nested"))
  #expect(projection.text.contains("•\u{200B}\u{200B} ordered item"))
  #expect(!projection.text.contains("**item**"))
  #expect(projection.text.contains("\u{200B} Name \t Value \u{200B}"))
  #expect(projection.text.contains("\u{200B} ─── \t ─── \u{200B}"))
  #expect(projection.text.contains("\u{200B} three \t four \u{200B}"))
  #expect(!projection.text.contains("```swift"))
  #expect(projection.text.contains("cover"))
  #expect(!projection.text.contains("cover.png"))
  #expect(projection.spans.contains { $0.kind == .strong })
}

/// The page is kept from one key to the next. What it says to change makes the same text and looks
/// as reading all of it again, and is no more than the lines that are drawn otherwise.
@Test func aKeptPageOfMarkdownChangesAsIfAllOfItWereReadAgain() {
  let start = "# One\n\n**two** words\n| a | b |\n| --- | --- |\n| c | d |\nlast"
  let steps: [(name: String, source: String, active: UInt32, lines: Int)] = [
    ("the first page", start, 0, 7),
    ("nothing", start, 0, 0),
    ("the caret goes a line down", start, 1, 2),
    ("a letter", start.replacingOccurrences(of: "words", with: "wordsx"), 1, 1),
    ("an accent of its own", start.replacingOccurrences(of: "words", with: "wor\u{301}ds"), 1, 1),
    ("the same as one letter", start.replacingOccurrences(of: "words", with: "wo\u{155}ds"), 1, 1),
    ("a block of code begins", start.replacingOccurrences(of: "\n\n", with: "\n```\n"), 1, 6),
    ("and ends", start, 1, 6),
    ("the table loses its line", start.replacingOccurrences(of: "| --- | --- |", with: "x"), 1, 3),
    ("the last line goes", String(start.dropLast(5)), 1, 3),
    ("a line break at the end", String(start.dropLast(4)), 1, 2),
    ("a line at the top", "new\n" + start, 1, 8),
    ("line breaks of two signs", "one\r\ntwo\r\nthree", 1, 3),
    ("a key among them", "one\r\ntwo!\r\nthree", 1, 1),
    ("no text", "", 0, 1),
  ]
  var page = WritingMarkdownPage()
  var kept = WritingMarkdownProjection(text: "", lines: [], spans: [])
  for step in steps {
    let change = page.update(source: step.source, firstLine: 0, activeLine: step.active)
    let whole = WritingMarkdownProjection.render(source: step.source, activeLine: step.active)
    #expect(change.projection.lines.count == step.lines, "\(step.name)")

    let text = (kept.text as NSString).replacingCharacters(
      in: change.range, with: change.projection.text)
    #expect(text.utf16.elementsEqual(whole.text.utf16), "\(step.name)")
    let start = change.projection.lines.first.map { Int($0.line) } ?? 0
    let changed = whole.lines[start..<(start + step.lines)]
    #expect(change.projection.lines.map(\.kind) == changed.map(\.kind), "\(step.name)")
    #expect(change.projection.lines.map(\.rawSyntax) == changed.map(\.rawSyntax), "\(step.name)")
    #expect(
      change.projection.lines.map { $0.range.location + change.range.location }
        == changed.map(\.range.location), "\(step.name)")
    #expect(change.projection.lines.map(\.range.length) == changed.map(\.range.length))
    let place = NSRange(
      location: change.range.location, length: change.projection.text.utf16.count)
    #expect(
      change.projection.spans.map { $0.location + place.location }
        == whole.spans.map(\.location).filter { NSLocationInRange($0, place) }, "\(step.name)")
    // The lines that it leaves as they were are drawn so in the whole page too.
    if step.lines > 0 {
      let after = whole.lines.count - start - step.lines
      let same = kept.lines.prefix(start) + kept.lines.suffix(after)
      let left = whole.lines.prefix(start) + whole.lines.suffix(after)
      #expect(same.map(\.kind) == left.map(\.kind), "\(step.name)")
      #expect(same.map(\.rawSyntax) == left.map(\.rawSyntax), "\(step.name)")
    }
    kept = whole
  }
}
