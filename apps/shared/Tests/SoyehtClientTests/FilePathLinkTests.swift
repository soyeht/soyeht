import Foundation
import SoyehtProtocol
import SwiftTerm
import SwiftUI
import Testing

@testable import SoyehtClient

@Test func filePathLinksCoverAgentTerminalAndCiLocations() {
  let text =
    "Agent: Sources/App.swift:12:7\n" + "Terminal: engine/src/main.rs:4\n"
    + "CI: ./apps/mac/Tests/WindowTests.swift:81:3"
  let references: [FilePathReference] = FilePathLinks.segments(in: text, dialect: .posix).compactMap
  { segment in
    guard case .reference(_, let reference) = segment else { return nil }
    return reference
  }

  #expect(
    references == [
      FilePathReference(path: "Sources/App.swift", line: 11, column: 6),
      FilePathReference(path: "engine/src/main.rs", line: 3),
      FilePathReference(path: "apps/mac/Tests/WindowTests.swift", line: 80, column: 2),
    ])
}

@Test func filePathLinksRejectUnsafeAmbiguousAndInvalidLocations() {
  let rejected = [
    "/private/tmp/file.swift:2:1",
    "../outside/file.swift:2:1",
    "https://example.test/file.swift:2:1",
    "file.swift:0:1",
    "file.swift:2:0",
    "identifier:2",
    "file.swift:4294967296",
  ]

  for value in rejected {
    #expect(FilePathReference.parse(value, dialect: .posix) == nil)
    #expect(FilePathLinks.segments(in: value, dialect: .posix) == [.plain(value)])
  }
}

@Test func filePathLinksPreserveEveryUnlinkedByteAndMultipleMatches() {
  let text = "See (src/one.rs:7), then README.md:18."
  let segments = FilePathLinks.segments(in: text, dialect: .posix)

  let rebuilt = segments.map { segment in
    switch segment {
    case .plain(let value), .reference(let value, _): value
    }
  }.joined()
  #expect(rebuilt == text)
  #expect(segments.count == 5)
}

@Test func filePathLinksHandleNonAsciiDecomposedAndUnspacedText() {
  let decomposed = "src/cafe\u{0301}_main.rs:12"
  #expect(
    FilePathReference.parse(decomposed, dialect: .posix)
      == FilePathReference(path: "src/cafe\u{0301}_main.rs", line: 11))
  #expect(FilePathReference.parse("src/😀/a.rs:1", dialect: .posix) == nil)
  let segments = FilePathLinks.segments(in: "查看src/café/app.rs:10", dialect: .posix)
  #expect(
    segments == [
      .plain("查看"),
      .reference("src/café/app.rs:10", FilePathReference(path: "src/café/app.rs", line: 9)),
    ])
}

@Test func filePathLinksDoNotSplitInsideACharacter() {
  let leadingKeycap = "1\u{FE0F}\u{20E3}/a.txt:1"
  let trailingKeycap = "foo.swift:1\u{FE0F}\u{20E3} bar.swift:2"
  for dialect in FilePathDialect.allCases {
    let first = FilePathLinks.segments(in: leadingKeycap, dialect: dialect)
    #expect(first == [.plain(leadingKeycap)])
    let second = FilePathLinks.segments(in: trailingKeycap, dialect: dialect)
    #expect(
      second == [
        .plain("foo.swift:1\u{FE0F}\u{20E3} "),
        .reference("bar.swift:2", FilePathReference(path: "bar.swift", line: 1)),
      ])
    for (text, segments) in [(leadingKeycap, first), (trailingKeycap, second)] {
      let joined = segments.map {
        switch $0 {
        case .plain(let value), .reference(let value, _): value
        }
      }.joined()
      #expect(joined == text)
      #expect(
        segments.reduce(0) { total, segment in
          switch segment {
          case .plain(let value), .reference(let value, _): total + value.count
          }
        } == text.count)
    }
    let linkedFirst = FilePathText.attributedText(
      AttributedString(leadingKeycap), dialect: dialect, linkWeb: true)
    #expect(linkedFirst.runs.allSatisfy { $0.link == nil })
    let linkedSecond = FilePathText.attributedText(
      AttributedString(trailingKeycap), dialect: dialect, linkWeb: true)
    let linkedLabels = linkedSecond.runs.compactMap { run -> String? in
      run.link == nil ? nil : String(linkedSecond[run.range].characters)
    }
    #expect(linkedLabels == ["bar.swift:2"])
  }
}

/// The cases of `contracts/vectors/file-paths.json`, which the desktop client passes as well:
/// each case is read by the dialects it names, or by both.
@Test func filePathLinksPassTheSharedVectorCases() throws {
  let cases = ContractVector.cases(try ContractVector.load("file-paths"), "cases")
  #expect(cases.count > 10)
  var read: Set<FilePathDialect> = []
  for item in cases {
    let text = try #require(item["text"].string)
    let named = try (item["dialects"].array ?? []).map { value -> FilePathDialect in
      switch try #require(value.string) {
      case "posix": .posix
      case "windows": .windows
      default: throw VectorError.unknownDialect
      }
    }
    let expected: [(String, FilePathReference)] = try (item["references"].array ?? []).map {
      let line = try #require($0["line"].int)
      return (
        try #require($0["label"].string),
        FilePathReference(
          path: try #require($0["path"].string), line: UInt32(line),
          column: $0["column"].int.map { UInt32($0) })
      )
    }
    for dialect in named.isEmpty ? FilePathDialect.allCases : named {
      read.insert(dialect)
      let found: [(String, FilePathReference)] = FilePathLinks.segments(in: text, dialect: dialect)
        .compactMap {
          guard case .reference(let label, let reference) = $0 else { return nil }
          return (label, reference)
        }
      let name = "\(item["name"].string ?? "") (\(dialect))"
      #expect(found.map(\.0) == expected.map(\.0), "\(name)")
      #expect(found.map(\.1) == expected.map(\.1), "\(name)")
    }
  }
  #expect(read == Set(FilePathDialect.allCases))
}

private enum VectorError: Error { case unknownDialect }

/// The `systems` cases of the same vector: which system's paths are read which way.
@MainActor @Test func aMachinesPathsAreReadAsItsSystemWritesThem() throws {
  let cases = ContractVector.cases(try ContractVector.load("file-paths"), "systems")
  #expect(cases.count > 4)
  #expect(EngineClient(socket: "").filePathDialect == .posix)
  for item in cases {
    let client = EngineClient(socket: "/tmp/dialect.sock")
    client.remote = RemoteMachineState(scope: "m1")
    client.remote.system = try item["system"].string.map { text in
      try JsonValue.string(text).decoded(MachineSystem.self)
    }
    let expected: FilePathDialect? =
      switch item["dialect"].string {
      case "posix": .posix
      case "windows": .windows
      default: nil
      }
    #expect(client.filePathDialect == expected, "\(item["system"].string ?? "not said")")
  }
}

/// A terminal's link is read the way its machine writes paths, and a share's path survives the
/// link a reply makes of it.
@MainActor @Test func aFileLinkOfAWindowsMachineOpensAsThatMachineWritesIt() throws {
  let client = EngineClient(socket: "/tmp/dialect.sock")
  client.remote = RemoteMachineState(scope: "m1")
  client.upsertPane(
    Pane(
      paneId: "p", workspaceId: "w", name: "shell", cwd: "C:/x", mode: .terminal, state: .idle,
      source: .none, confidence: 1, phrase: "", generation: 1, cols: 80, rows: 24, record: false))
  var opened: [String] = []
  let host = TerminalHost(
    client: client, paneId: "p", acceptsInput: true, openFile: { opened.append($1.path) })
  let link = #"C:\x\a.rs:3"#
  host.requestOpenLink(source: TerminalView(frame: .zero), link: link, params: [:])
  #expect(opened.isEmpty)
  client.remote.system = .windows
  host.requestOpenLink(source: TerminalView(frame: .zero), link: link, params: [:])
  #expect(opened == ["C:/x/a.rs"])

  for label in [#"\\server\share\a.rs:3"#, link, #"src\a.rs:3"#] {
    let reference = try #require(FilePathReference.parse(label, dialect: .windows))
    let url = try #require(FilePathText.url(for: reference))
    #expect(FilePathText.reference(from: url, dialect: .windows) == reference, "\(label)")
  }
  let written = FilePathReference(path: "../a.rs", line: 0)
  let url = try #require(FilePathText.url(for: written))
  #expect(FilePathText.reference(from: url, dialect: .windows) == nil)
}

/// A view that opens web addresses and no files marks no file, and a file named inside an address
/// is part of that address.
@Test func aPathIsALinkOnlyWhereItOpensAndNeverInsideAnAddress() {
  func links(_ text: String, _ dialect: FilePathDialect?) -> [String] {
    let linked = FilePathText.attributedText(
      AttributedString(text), dialect: dialect, linkWeb: true)
    return linked.runs.compactMap { run in
      run.link.map { _ in String(linked[run.range].characters) }
    }
  }
  let page = "https://ci.example.test/view?file=src/app.rs:10"
  #expect(EnvironmentValues().filePathOpenAction.dialect == nil)
  #expect(links("See foo.swift:12 and \(page)", nil) == [page])
  #expect(links("See foo.swift:12 and \(page)", .posix) == ["foo.swift:12", page])
}

@Test func filePathLinksCountOnlyValidReferencesTowardTheCap() {
  let invalid = Array(repeating: "../skip.rs:1", count: ClientPolicy.capsFileLinks)
  let valid = (1...(ClientPolicy.capsFileLinks + 2)).map { "src/f\($0).rs:\($0)" }
  let text = (invalid + valid).joined(separator: " ")
  let expected = Array(valid.prefix(ClientPolicy.capsFileLinks))
  for dialect in FilePathDialect.allCases {
    let found = FilePathLinks.matches(in: text, dialect: dialect)
    #expect(found.map { String(text[$0.range]) } == expected)
  }
}
