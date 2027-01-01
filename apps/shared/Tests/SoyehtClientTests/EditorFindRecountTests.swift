#if os(macOS)
  import Foundation
  import SoyehtProtocol
  import Testing

  @testable import SoyehtClient

  /// The find bar counts the matches again after every change of the text (contract 09, item 9b).
  @MainActor @Suite struct EditorFindRecountTests {
    private func find(_ query: String, on surface: CaretSurface) -> EditorFindController {
      let find = EditorFindController(client: surface.engine.client, fileId: "file-1")
      find.present(replace: false, selection: nil, selectedText: nil)
      find.setQuery(query)
      return find
    }

    /// Counts again after an X was typed on line 11, then types a Y behind it.
    private func countAgainAndType(_ find: EditorFindController, on surface: CaretSurface)
      async throws
    {
      try await surface.settle(revision: 2)
      find.refresh()
      try await until { find.result?.revision == "2" }
      surface.draw()
      surface.type("Y")
      try await surface.settle(revision: 3)
      #expect(surface.engine.lines[10] == "XYline 11")
      #expect(surface.engine.lines[80] == "line 81")
    }

    /// The person clicked elsewhere in the text and types there while the bar is open.
    @Test func countingTheMatchesAgainMovesNoCaret() async throws {
      let surface = try await CaretSurface(numberedLines(100))
      let find = find("line 81", on: surface)
      try await until {
        surface.draw()
        return surface.position == [80, 0] && find.hasMatches
      }
      try surface.click(line: 10, column: 0)
      surface.type("X")
      try await countAgainAndType(find, on: surface)
    }

    @Test func aSearchOnItsWayStillGoesToItsMatchWhenTheTextChanges() async throws {
      let surface = try await CaretSurface(numberedLines(100))
      let find = find("line 81", on: surface)
      find.refresh()
      try await until { find.hasMatches }
      surface.draw()
      #expect(surface.position == [80, 0])
    }

    /// The engine owes the answer to the search, or to an edit that has to be in the file first.
    @Test(arguments: [RequestMethod.fileFind, .fileWrite])
    func theBarSaysWhyThereIsNoCountWhileTheEngineDoesNotAnswer(owed: RequestMethod) async throws {
      let surface = try await CaretSurface(numberedLines(100))
      let (client, answer) = (surface.engine.client, HeldRead())
      let engine = try #require(client.requestStub)
      client.requestStub = { method, params in
        if method == owed, !answer.isAsked { try await answer.hold() }
        return try await engine(method, params)
      }
      try surface.click(line: 10, column: 0)
      surface.type("X")
      let find = EditorFindController(client: client, fileId: "file-1")
      find.patience = .zero
      find.present(replace: false, selection: nil, selectedText: "line 81")
      try await until { answer.isAsked && !find.status.isEmpty }
      #expect(find.status == ClientPolicy.editorFindWaiting)
      #expect(find.problem == nil)
      answer.resume()
      try await until { find.hasMatches }
      #expect(find.status == "1 of 1")
    }

    @Test func aSearchClosedOnItsWayMovesNoCaret() async throws {
      let surface = try await CaretSurface(numberedLines(100))
      let (client, answer) = (surface.engine.client, HeldRead())
      let engine = try #require(client.requestStub)
      client.requestStub = { method, params in
        if method == .fileFind, !answer.isAsked { try await answer.hold() }
        return try await engine(method, params)
      }
      try surface.click(line: 10, column: 0)
      let find = find("line 81", on: surface)
      try await until { answer.isAsked }
      let search = try #require(find.pending)
      find.close()
      answer.resume()
      await search.value
      surface.draw()
      #expect(surface.position == [10, 0])
      #expect(client.editorNavigationTarget == nil)
    }

    /// Nothing waits any more, so the bar does not say that it still does.
    @Test func aSearchThatGotNoAnswerInTimeSaysSo() async throws {
      let surface = try await CaretSurface(numberedLines(100))
      surface.engine.client.requestStub = { method, _ in
        throw ClientFailure.requestTimeout(method.rawValue)
      }
      let find = find("line 81", on: surface)
      try await until { find.problem != nil }
      #expect(find.status == ClientFailure.timeout.localizedDescription)
    }

    private func holdFirst(_ target: RequestMethod, on client: EngineClient) throws -> HeldRead {
      let hold = HeldRead()
      let engine = try #require(client.requestStub)
      var held = false
      client.requestStub = { method, params in
        if method == target, !held {
          held = true
          try await hold.hold()
        }
        return try await engine(method, params)
      }
      return hold
    }

    private struct FakeReplace: Encodable {
      let file: FileDocument
      let replaced: UInt32
      let cursor: TextPosition
      let changedLines: [UInt32]
    }

    @Test func nothingIsReplacedByTheMatchesOfOtherWords() async throws {
      let surface = try await CaretSurface(numberedLines(100))
      let find = find("line 11", on: surface)
      find.patience = .seconds(10)
      try await until { find.hasMatches }
      let hold = try holdFirst(.fileFind, on: surface.engine.client)
      find.replacement = "X"
      find.setQuery("line 81")
      try await until { hold.isAsked }
      #expect(find.status == "1 of 1")
      #expect(!find.hasMatches)
      let pending = find.pending
      find.replaceCurrent()
      find.replaceAll()
      #expect(find.pending == pending)
      // Return looks for the new words at once.
      find.nextMatch()
      hold.resume()
      try await until { find.hasMatches }
      #expect(find.result?.current?.range.start.line == 80)
      find.setOptions(EditorFindOptions(caseSensitive: true))
      #expect(find.status == "1 of 1")
      #expect(!find.hasMatches)
      try await until { find.hasMatches }
    }

    @Test func cancelledReplaceDoesNotLetRefreshCancelNextReplace() async throws {
      let surface = try await CaretSurface(numberedLines(100))
      let find = find("line 1", on: surface)
      try await until { find.hasMatches }
      let client = surface.engine.client
      let file = try #require(client.editorFiles["file-1"]?.file)
      let engine = try #require(client.requestStub)
      let (first, second) = (HeldRead(), HeldRead())
      var (replaces, replaced) = (0, false)
      client.requestStub = { method, params in
        if method == .fileReplace {
          replaces += 1
          if replaces == 1 {
            try await first.hold()
            throw CancellationError()
          }
          if replaces == 2 {
            try await second.hold()
            replaced = true
            return try .encoded(
              FakeReplace(
                file: file, replaced: 1, cursor: TextPosition(line: 0, column: 6),
                changedLines: []))
          }
        }
        if method == .fileFind, replaced {
          let range = SoyehtProtocol.TextRange(
            start: TextPosition(line: 9, column: 0), end: TextPosition(line: 9, column: 6))
          return try .encoded(
            FileFindResult(
              revision: file.revision, total: 1, current: FileFindMatch(index: 0, range: range),
              visible: []))
        }
        return try await engine(method, params)
      }
      find.replacement = "DONE"
      find.replaceCurrent()
      try await until { first.isAsked }
      let task1 = try #require(find.pending)
      // A second press waits for the first.
      #expect(!find.hasMatches)
      find.replaceCurrent()
      find.replaceAll()
      #expect(find.pending == task1)
      find.nextMatch()
      find.replaceCurrent()
      let task2 = try #require(find.pending)
      first.resume()
      await task1.value
      try await until { second.isAsked }
      find.refresh()
      second.resume()
      await task2.value
      surface.draw()
      #expect(surface.position == [9, 0])
      #expect(find.result?.current?.range.start.line == 9)
    }

    @Test func scrollingToLandingPageDuringFindStillFetchesVisibleMatches() async throws {
      let surface = try await CaretSurface(numberedLines(100))
      let client = surface.engine.client
      let base = try #require(client.editorFiles["file-1"]?.viewport)
      let page0 = FileReadResult(
        file: base.file, source: .buffer, fromLine: 0, toLine: 50,
        lines: Array(base.lines[0..<50]))
      let page1 = FileReadResult(
        file: base.file, source: .buffer, fromLine: 50, toLine: 100,
        lines: Array(base.lines[50..<100]))
      let engine = try #require(client.requestStub)
      let hold = HeldRead()
      var (reads, finds) = (0, 0)
      client.requestStub = { method, params in
        if method == .fileRead {
          reads += 1
          return try .encoded(reads == 1 ? page0 : page1)
        }
        if method == .fileFind {
          finds += 1
          if finds == 1 { try await hold.hold() }
        }
        return try await engine(method, params)
      }
      try await client.reloadEditorPage("file-1", showing: 0)
      let query = EditorFindOptions().query("line 81")
      let searching = Task {
        try await client.findInEditorFile(
          "file-1", query: query, from: TextPosition(line: 0, column: 0), direction: .next)
      }
      try await until { hold.isAsked }
      try await client.reloadEditorPage("file-1", showing: 80)
      hold.resume()
      let found = try await searching.value
      #expect(finds == 2)
      #expect(found.current?.range.start.line == 80)
    }

    @Test func typingDuringASearchKeepsTheCaretWhereThePersonTypes() async throws {
      let surface = try await CaretSurface(numberedLines(100))
      try surface.click(line: 10, column: 0)
      let find = find("line 81", on: surface)
      surface.type("X")
      find.keepCaret()
      try await countAgainAndType(find, on: surface)
      #expect(surface.position == [10, 2])
      #expect(find.hasMatches)
    }
  }
#endif
