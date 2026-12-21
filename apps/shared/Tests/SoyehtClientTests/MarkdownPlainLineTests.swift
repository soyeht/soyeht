import Foundation
import Testing

@testable import SoyehtClient

private struct PlainLineCase: Decodable {
  var name: String
  var markdown: String
  var line: String
}

private struct PlainLineFile: Decodable {
  var cases: [PlainLineCase]
}

/// The plain line of an agent's Markdown: the desktop client's Rust parser passes the same file
/// (`contracts/vectors/plain-line.json`).
@Test func everySharedVectorGivesItsPlainLine() throws {
  let file = URL(fileURLWithPath: #filePath)
    .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
    .deletingLastPathComponent().deletingLastPathComponent()
    .appendingPathComponent("contracts/vectors/plain-line.json")
  let cases = try JSONDecoder().decode(PlainLineFile.self, from: Data(contentsOf: file)).cases
  #expect(!cases.isEmpty)
  for item in cases {
    #expect(MarkdownReply.plainLine(item.markdown) == item.line, "\(item.name)")
  }
}
