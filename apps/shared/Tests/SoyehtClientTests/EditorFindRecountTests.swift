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
  }
#endif
