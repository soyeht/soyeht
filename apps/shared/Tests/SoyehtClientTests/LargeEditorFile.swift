#if os(macOS)
  import Foundation
  import Observation
  import SoyehtProtocol
  import Testing

  @testable import SoyehtClient

  /// The lines `from..<from + count` of a file of `total` lines, each naming itself.
  func largeFilePage(total: UInt32, from: UInt32, count: UInt32 = 2_000) -> FileReadResult {
    let start = min(from, total)
    let end = start + min(count, total - start)
    let file = FileDocument(
      fileId: "file-1", paneId: "pane-1", workspaceId: "workspace-1", path: "large.txt",
      language: .plain_text, revision: "3", diskRevision: "3", lineCount: total,
      byteCount: "100", dirty: false, conflicted: false, watching: true)
    return FileReadResult(
      file: file, source: .buffer, fromLine: start, toLine: end,
      lines: (start..<end).map { EditorLine(line: $0, text: "line \($0)", highlights: []) })
  }

  /// A client whose engine holds one file of `total` lines and answers its reads, and a find
  /// with one match on the last line.
  @MainActor struct LargeEditorFile {
    let client = EngineClient(socket: "/tmp/sn-editor-large/engine.sock")
    let server: FakeEngineServer
    let wire: Wire
    let reader: Task<Void, Never>
    let applier: Task<Void, Never>

    init(total: UInt32) async throws {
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
        return try? .encoded(largeFilePage(total: total, from: from, count: count))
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
      client.acceptEditorRead(largeFilePage(total: total, from: 0))
    }

    var page: FileReadResult { client.editorFiles["file-1"]!.viewport! }

    var readsFrom: [Int] {
      server.requests.filter { $0.method == RequestMethod.fileRead.rawValue }
        .compactMap { $0.params["fromLine"].int }
    }

    /// Where the pending navigation lands in the loaded page, as the view applies it.
    func landing() throws -> (range: NSRange, target: EditorNavigationTarget, text: NSString) {
      let target = try #require(client.editorNavigationTarget)
      let range = try #require(EditorViewportPaging.landing(target, in: page))
      return (range, target, page.lines.map(\.text).joined(separator: "\n") as NSString)
    }

    /// The line the pending navigation named when the page on screen next changed.
    func lineNamedAtTheNextPage() -> Seen {
      let seen = Seen()
      withObservationTracking {
        _ = client.editorFiles
      } onChange: { [client] in
        MainActor.assumeIsolated { seen.line = client.editorNavigationTarget?.position.line }
      }
      return seen
    }

    final class Seen: @unchecked Sendable { var line: UInt32? }

    func stop(sourceLocation: SourceLocation = #_sourceLocation) {
      reader.cancel()
      applier.cancel()
      wire.close()
      server.stop(sourceLocation: sourceLocation)
    }
  }
#endif
