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
      try await surface.settle(revision: 2)
      find.refresh()
      try await until { find.result?.revision == "2" }
      surface.draw()
      surface.type("Y")
      try await surface.settle(revision: 3)
      #expect(surface.engine.lines[10] == "XYline 11")
      #expect(surface.engine.lines[80] == "line 81")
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
      find.close()
      client.requestStub = engine
      answer.resume()
      // Asked after it, so answered after it.
      _ = try await client.recountEditorFind(
        "file-1",
        query: FileFindQuery(text: "line 81", caseSensitive: false, wholeWord: false, regex: false),
        from: TextPosition(line: 0, column: 0))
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
      #expect(find.status == "The engine did not respond in time.")
    }
  }
#endif
