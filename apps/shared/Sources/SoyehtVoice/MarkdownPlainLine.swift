import Foundation

extension MarkdownReply {
  /// The text of `markdown` with its markers taken off, on one line: a bullet list's marker goes,
  /// an ordered one keeps its number, a link is its text, an image its alt text, code its text.
  /// Every run of whitespace, line breaks included, is one space; nothing left is an empty
  /// string. The text is parsed as a reply that is still arriving, so a bold word or a code span
  /// a line was cut in is closed. The rule is `contracts/vectors/plain-line.json`, which the
  /// desktop client passes too (`soyeht_client::markdown::plain_line`).
  public static func plainLine(_ markdown: String) -> String {
    var pieces: [String] = []
    collect(parse(markdown, streaming: true), into: &pieces)
    return pieces.joined(separator: " ").split(whereSeparator: \.isWhitespace)
      .joined(separator: " ")
  }

  private static func text(_ runs: [MarkdownRun]) -> String {
    runs.map(\.text).joined()
  }

  private static func collect(_ blocks: [MarkdownBlock], into pieces: inout [String]) {
    for block in blocks {
      switch block {
      case .paragraph(let runs), .heading(_, let runs):
        pieces.append(text(runs))
      case .code(_, let code):
        pieces.append(code)
      case .quote(let inner):
        collect(inner, into: &pieces)
      case .list(let start, let items):
        for (index, item) in items.enumerated() {
          if let start { pieces.append("\(start + index).") }
          collect(item, into: &pieces)
        }
      case .table(let header, let rows):
        for cell in header + rows.flatMap({ $0 }) { pieces.append(text(cell)) }
      case .rule:
        break
      }
    }
  }
}
