import Foundation
import Testing

@testable import SoyehtClient
@testable import SoyehtVoice

/// A vector's expected blocks, as `contracts/vectors/markdown.json` writes them.
private struct ExpectedBlock: Decodable {
  struct Run: Decodable {
    var text: String
    var bold: Bool?
    var italic: Bool?
    var strike: Bool?
    var code: Bool?
    var link: String?

    var run: MarkdownRun {
      MarkdownRun(
        text, bold: bold ?? false, italic: italic ?? false, strike: strike ?? false,
        code: code ?? false, link: link)
    }
  }

  var type: String
  var level: Int?
  var inlines: [Run]?
  var language: String?
  var text: String?
  var blocks: [ExpectedBlock]?
  var ordered: Bool?
  var start: Int?
  var items: [[ExpectedBlock]]?
  var header: [[Run]]?
  var rows: [[[Run]]]?

  var block: MarkdownBlock {
    let runs = (inlines ?? []).map(\.run)
    switch type {
    case "paragraph": return .paragraph(runs)
    case "heading": return .heading(level: level ?? 0, runs)
    case "code": return .code(language: language, text: text ?? "")
    case "quote": return .quote((blocks ?? []).map(\.block))
    case "list": return .list(start: start, items: (items ?? []).map { $0.map(\.block) })
    case "table":
      return .table(
        header: (header ?? []).map { $0.map(\.run) },
        rows: (rows ?? []).map { $0.map { $0.map(\.run) } })
    default: return .rule
    }
  }
}

private struct Vector: Decodable {
  var name: String
  var markdown: String
  var streaming: Bool
  var blocks: [ExpectedBlock]
}

private func vectors() throws -> [Vector] {
  let file = URL(fileURLWithPath: #filePath)
    .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
    .deletingLastPathComponent().deletingLastPathComponent()
    .appendingPathComponent("contracts/vectors/markdown.json")
  return try JSONDecoder().decode([Vector].self, from: Data(contentsOf: file))
}

/// The rules every client shares: the desktop client's Rust parser passes the same file.
@Test func everySharedVectorParsesToItsBlocks() throws {
  let all = try vectors()
  #expect(all.count > 50)
  for vector in all {
    let parsed = MarkdownReply.parse(vector.markdown, streaming: vector.streaming)
    #expect(parsed == vector.blocks.map(\.block), "\(vector.name)")
  }
}

/// A reply arrives in pieces: no prefix of a realistic reply may fail to parse, and the finished
/// text parses to the same blocks whether or not it was streamed.
@Test func everyPrefixOfAReplyParsesWhileStreaming() throws {
  let reply = try #require(try vectors().first { $0.name == "realistic reply" }).markdown
  var prefix = ""
  for character in reply {
    prefix.append(character)
    _ = MarkdownReply.parse(prefix, streaming: true)
  }
  #expect(
    MarkdownReply.parse(reply, streaming: true) == MarkdownReply.parse(reply, streaming: false))
}

/// What the Copy button of a code block puts on the pasteboard is the block's text: no fence, no
/// language tag, the closing newline dropped and the whitespace inside kept.
@Test func aCodeBlockCopiesItsTextAlone() {
  let command = "cd /Users/me/project && codex"
  let cases: [(markdown: String, copied: String)] = [
    ("```sh\n\(command)\n```", command),
    ("```\n\(command)\n```", command),
    ("~~~bash title=x\n\(command)\n~~~", command),
    ("```sh\n  indented  \n\tnext\n```", "  indented  \n\tnext"),
    ("before\n\n```\ncode\n```\n\nafter", "code"),
  ]
  for (markdown, copied) in cases {
    let texts = MarkdownReply.parse(markdown, streaming: false).compactMap { block -> String? in
      if case .code(_, let text) = block { return text }
      return nil
    }
    #expect(texts == [copied], "\(markdown)")
  }
}

@Test func openFenceDetectionHandlesCRLF() {
  #expect(MarkdownStreaming.hasOpenFence("intro\r\n```py\r\nx"))
  #expect(!MarkdownStreaming.hasOpenFence("intro\r\n```\r\nx\r\n```"))
}
