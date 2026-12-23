#if os(macOS)
  import Foundation
  import Observation
  import SoyehtProtocol
  import Testing

  @testable import SoyehtClient

  private func document(lines total: UInt32) -> FileDocument {
    FileDocument(
      fileId: "file-1", paneId: "pane-1", workspaceId: "workspace-1", path: "large.txt",
      language: .plain_text, revision: "3", diskRevision: "3", lineCount: total,
      byteCount: "100", dirty: false, conflicted: false, watching: true)
  }

  /// The lines `from..<from + count` of a file of `total` lines, each naming itself.
  private func page(total: UInt32, from: UInt32, count: UInt32 = 2_000) -> FileReadResult {
    let start = min(from, total)
    let end = start + min(count, total - start)
    return FileReadResult(
      file: document(lines: total), source: .buffer, fromLine: start, toLine: end,
      lines: (start..<end).map { EditorLine(line: $0, text: "line \($0)", highlights: []) })
  }

  private func selection(line: UInt32) -> SoyehtProtocol.TextRange {
    let caret = TextPosition(line: line, column: 0)
    return SoyehtProtocol.TextRange(start: caret, end: caret)
  }

  /// A client whose engine holds one file of `total` lines and answers reads and finds.
  @MainActor private struct LargeFile {
    let client = EngineClient(socket: "/tmp/sn-editor-boundary/engine.sock")
    let server: FakeEngineServer
    let wire: Wire
    let reader: Task<Void, Never>
    let applier: Task<Void, Never>

    init(total: UInt32, loaded: UInt32 = 0) async throws {
      server = try FakeEngineServer(answer: { request in
        if request.method == RequestMethod.fileFind.rawValue {
          let range = SoyehtProtocol.TextRange(
            start: TextPosition(line: total - 1, column: 0),
            end: TextPosition(line: total - 1, column: 4))
          return try? .encoded(
            FileFindResult(
              revision: "3", total: 1, current: FileFindMatch(index: 0, range: range),
              visible: []))
        }
        let from = UInt32(request.params["fromLine"].int ?? 0)
        let count = UInt32(request.params["lineCount"].int ?? 0)
        return try? .encoded(page(total: total, from: from, count: count))
      })
      wire = try await server.openedWire()
      client.channel.attach(wire)
      let (wire, pending, queue) = (wire, client.channel.pending, IncomingQueue())
      reader = Task.detached { await EngineReader.run(wire: wire, pending: pending, queue: queue) }
      applier = Task { [client] in
        while true {
          let batch = await queue.next()
          if batch.isEmpty { return }
          for item in batch { try? client.receive(item) }
        }
      }
      client.acceptEditorRead(page(total: total, from: loaded))
    }

    var page1: FileReadResult { client.editorFiles["file-1"]!.viewport! }

    var readsFrom: [Int] {
      server.requests.filter { $0.method == RequestMethod.fileRead.rawValue }
        .compactMap { $0.params["fromLine"].int }
    }

    /// Where the pending navigation lands in the loaded page, as the view applies it.
    func landing() throws -> (range: NSRange, shown: NSRange, text: NSString) {
      let target = try #require(client.editorNavigationTarget)
      let range = try #require(EditorViewportPaging.landing(target, in: page1))
      let text = page1.lines.map(\.text).joined(separator: "\n") as NSString
      return (range, target.revealed(in: range), text)
    }

    func stop() {
      reader.cancel()
      applier.cancel()
      wire.close()
      server.stop()
    }
  }

  @Test func theTextHeldReachesAnEndOfTheFileOnlyWhenItHoldsThatLine() {
    let middle = page(total: 20_000, from: 4_000)
    #expect(!EditorDocumentBoundary.start.isHeld(by: middle))
    #expect(!EditorDocumentBoundary.end.isHeld(by: middle))
    let whole = page(total: 30, from: 0)
    #expect(EditorDocumentBoundary.start.isHeld(by: whole))
    #expect(EditorDocumentBoundary.end.isHeld(by: whole))
    #expect(EditorDocumentBoundary.end.isHeld(by: page(total: 20_000, from: 18_000)))
  }

  @MainActor @Test func theEndAndThenTheStartOfAFileAreReadAndReached() async throws {
    let file = try await LargeFile(total: 20_000)
    defer { file.stop() }
    try await file.client.goToEditorBoundary("file-1", .end, extending: nil)
    // One page, the one that holds the last line.
    #expect(file.readsFrom == [19_499])
    var landed = try file.landing()
    #expect(landed.range == NSRange(location: landed.text.length, length: 0))
    #expect(file.client.editorNavigationTarget?.position.line == 19_999)

    try await file.client.goToEditorBoundary("file-1", .start, extending: nil)
    #expect(file.readsFrom == [19_499, 0])
    landed = try file.landing()
    #expect(landed.range == NSRange(location: 0, length: 0))
    #expect(file.page1.fromLine == 0)
  }

  @MainActor @Test func aSelectionToTheEndKeepsItsStartWhenOnePageHoldsBoth() async throws {
    let file = try await LargeFile(total: 2_400)
    defer { file.stop() }
    try await file.client.goToEditorBoundary("file-1", .end, extending: selection(line: 1_000))
    #expect(file.readsFrom == [400])
    let landed = try file.landing()
    let selected = landed.text.substring(with: landed.range)
    #expect(selected.hasPrefix("line 1000\n") && selected.hasSuffix("line 2399"))
    // The side that moved is the one brought into view.
    #expect(landed.shown == NSRange(location: landed.text.length, length: 0))
  }

  @MainActor @Test func aSelectionLongerThanAPageStartsAtThePagesEdge() async throws {
    let file = try await LargeFile(total: 20_000)
    defer { file.stop() }
    try await file.client.goToEditorBoundary("file-1", .end, extending: selection(line: 5))
    let landed = try file.landing()
    #expect(landed.range == NSRange(location: 0, length: landed.text.length))
  }

  @MainActor @Test func aSelectionToTheStartEndsWhereItStood() async throws {
    let file = try await LargeFile(total: 20_000)
    defer { file.stop() }
    // The page holds the first line, the window of it in the view does not: no read.
    try await file.client.goToEditorBoundary("file-1", .start, extending: selection(line: 900))
    #expect(file.readsFrom.isEmpty)
    let landed = try file.landing()
    #expect(landed.range.location == 0)
    #expect(landed.text.substring(from: NSMaxRange(landed.range)).hasPrefix("line 900\n"))
    #expect(landed.shown == NSRange(location: 0, length: 0))
  }

  @MainActor @Test func theTextViewKeepsTheKeyWhenItHoldsTheEnd() async throws {
    let file = try await LargeFile(total: 30)
    defer { file.stop() }
    #expect(!file.client.reachEditorBoundary(.end, held: file.page1, extending: nil))
    #expect(!file.client.reachEditorBoundary(.start, held: file.page1, extending: nil))
    #expect(file.client.editorNavigationTarget == nil && file.server.requests.isEmpty)
  }

  /// The view renders a page as soon as it is read: the match is already named by then.
  @MainActor @Test func theLastMatchIsNamedBeforeItsPageIsRead() async throws {
    let file = try await LargeFile(total: 20_000)
    defer { file.stop() }
    let client = file.client
    final class Seen: @unchecked Sendable { var line: UInt32? }
    let seen = Seen()
    withObservationTracking {
      _ = client.editorFiles
    } onChange: {
      MainActor.assumeIsolated { seen.line = client.editorNavigationTarget?.position.line }
    }
    try await client.findInEditorFile(
      "file-1", query: EditorFindOptions().query("line"),
      from: TextPosition(line: 0, column: 0), direction: .previous)
    #expect(seen.line == 19_999)
    #expect(try file.landing().range.length == 4)
  }

  @Test func vimGoToFirstAndLastLineNameTheEndOfTheFile() {
    var vim = EditorVimMachine()
    func press(_ key: String) -> EditorVimResult {
      vim.handle(
        .character(key), text: "one\ntwo", viewportStartLine: 0,
        selections: [NSRange(location: 1, length: 0)], language: .plain_text)
    }
    #expect(press("G").boundary == .end)
    #expect(press("g").boundary == nil)
    #expect(press("g").boundary == .start)
    #expect(press("j").boundary == nil)
    // An operator works on the text it holds, as before.
    _ = press("d")
    #expect(press("G").boundary == nil)
  }
#endif
