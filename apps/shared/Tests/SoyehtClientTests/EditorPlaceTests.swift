#if os(macOS)
  import AppKit
  import Foundation
  import SoyehtProtocol
  import Testing

  @testable import SoyehtClient

  /// A text that is made anew, after another tab, another workspace or a zoom, is where the person
  /// left it (contract 09, item 9f).
  @MainActor @Suite struct EditorPlaceTests {
    /// The view shows line 3,000 of the file and has the caret at line 3,010, on a page of the
    /// middle.
    private func reading() async throws -> CaretSurface {
      let surface = try await CaretSurface(numberedLines(9_000))
      surface.scroll(to: 3_000)
      try await surface.settle()
      try surface.click(line: 3_010, column: 2)
      return surface
    }

    @Test func aNewViewOfAFileHasItsSelectionAndItsScrollPosition() async throws {
      let before = try await reading()
      before.extend(by: 4)
      let reads = before.engine.reads
      let after = CaretSurface(over: before.engine)
      #expect(after.selection == [[3_010, 2], [3_010, 6]])
      #expect(after.visibleFrom == 3_000)
      try await after.settle()
      #expect(before.engine.reads == reads)

      after.type("X")
      try await after.settle(revision: 2)
      #expect(after.engine.lines[3_010] == "liX011")
    }

    /// The person scrolled away from the caret before the pane went.
    @Test func aCaretOffTheScreenIsStillThePlaceOfTheNextKey() async throws {
      let before = try await reading()
      before.scroll(to: 6_000)
      try await before.settle()
      let after = CaretSurface(over: before.engine)
      #expect(after.position == [3_010, 2])
      #expect(after.visibleFrom == 6_000)
      after.type("X")
      try await after.settle(revision: 2)
      #expect(after.engine.lines[3_010] == "liXne 3011")
    }

    /// Another program made the file shorter while the pane was not drawn.
    @Test func thePlaceNeverPassesTheEndOfTheFile() async throws {
      let before = try await reading()
      before.extend(by: 4)
      try before.engine.truncate(to: 50)
      try await until { before.engine.isSettled }
      let after = CaretSurface(over: before.engine)
      #expect(after.position == [49, 7])
      #expect(after.visibleFrom <= 49)
      after.type("X")
      try await after.settle(revision: 3)
      #expect(after.engine.lines.last == "line 50X")
    }

    @Test func aLineThatGotShorterHasTheCaretAtItsEnd() async throws {
      let before = try await CaretSurface("one\ntwo\nthree")
      try before.click(line: 2)
      before.engine.change(to: "one\ntwo\nth")
      try await before.engine.client.refreshEditorFile("file-1")
      #expect(CaretSurface(over: before.engine).position == [2, 2])
    }

    /// A new view does not go back to the last jump, and goes to one that was made since.
    @Test func aJumpIsDoneOnce() async throws {
      let before = try await reading()
      try await before.engine.client.goToEditorLine("file-1", line: 3_100)
      before.draw()
      #expect(before.position == [3_100, 0])
      try before.click(line: 3_120, column: 1)
      #expect(CaretSurface(over: before.engine).position == [3_120, 1])

      try await before.engine.client.goToEditorLine("file-1", line: 3_200)
      #expect(CaretSurface(over: before.engine).position == [3_200, 0])
    }

    /// A pane has one place, in the file it shows, for as long as it is open.
    @Test func aPlaceIsOfOnePaneAndOneFileAndGoesWithThePane() {
      var closed: Set<String> = []
      let places = EditorPlaces { !closed.contains($0) }
      func file(_ fileId: String, in paneId: String) -> FileDocument {
        var file = largeFilePage(total: 9_000, from: 0).file
        (file.fileId, file.paneId) = (fileId, paneId)
        return file
      }
      func select(_ line: UInt32, in file: FileDocument) {
        places.select([], caret: TextPosition(line: line, column: 2), in: file) { _ in nil }
      }
      let (left, right) = (file("file-1", in: "pane-1"), file("file-1", in: "pane-2"))
      select(10, in: left)
      select(20, in: right)
      places.move(left, by: EditorLineMove(page: 1, from: 4, by: 3))
      #expect(place(places[left]?.selections.first?.start) == [13, 2])
      #expect(place(places[right]?.selections.first?.start) == [20, 2])

      let next = file("file-2", in: "pane-1")
      #expect(places[next] == nil)
      select(5, in: next)
      #expect(places[left] == nil)

      places.keep(only: ["pane-1"])
      #expect(places[right] == nil)
      places.forget("pane-1")
      #expect(places[next] == nil)
      closed = ["file-2"]
      select(6, in: next)
      #expect(places[next] == nil)
    }

    /// With soft wrap a line takes other rows at another width: the line at the top stays there.
    @Test func theTopOfTheViewIsALineAndNotAHeight() {
      let text = ["short", String(repeating: "x", count: 40), "third", "fourth"].joined(
        separator: "\n")
      func layout(_ columns: Int?) -> EditorWrapLayout {
        EditorWrapLayout(text: text, columns: columns)
      }
      func top(_ y: Double) -> EditorPlace.Top {
        EditorPlace.Top(y: y, left: 0, in: layout(10), fromLine: 100, lineHeight: 20)
      }
      // The page starts at line 100, and one row and four rows lie above its third line.
      let third = top(105 * 20 + 5)
      #expect(third.line == 102)
      #expect(third.y(in: layout(10), fromLine: 100, lineHeight: 20) == 105 * 20 + 5)
      #expect(third.y(in: layout(nil), fromLine: 100, lineHeight: 20) == 102 * 20 + 5)
      // The last row of the long line, which has one row now.
      #expect(top(104 * 20).y(in: layout(nil), fromLine: 100, lineHeight: 20) == 102 * 20)
      // In the space over the first line, above the page and below it.
      for y in [-10.0, 30.0, 4_000.0] {
        #expect(top(y).y(in: layout(10), fromLine: 100, lineHeight: 20) == y)
      }
    }

    @Test func aTextIsScrolledBackDownAndSidewaysAndNoFurtherThanItReaches() {
      let text = NSTextView(usingTextLayoutManager: false)
      let scroll = NSScrollView(frame: NSRect(x: 0, y: 0, width: 300, height: 200))
      scroll.documentView = text
      EditorTextLayout.configure(text)
      text.string = Array(repeating: String(repeating: "x", count: 200), count: 100).joined(
        separator: "\n")
      EditorTextLayout.fit(text, visible: scroll.contentSize, documentHeight: 2_000)

      EditorTextLayout.scroll(text, to: NSPoint(x: 120, y: 400))
      #expect(scroll.contentView.bounds.origin == NSPoint(x: 120, y: 400))
      EditorTextLayout.scroll(text, to: NSPoint(x: 0, y: 1_000_000))
      #expect(scroll.contentView.bounds.maxY == text.frame.height)
      #expect(scroll.contentView.bounds.minX == 0)
      EditorTextLayout.scroll(text, to: NSPoint(x: 1_000_000, y: 0))
      #expect(abs(scroll.contentView.bounds.maxX - text.frame.width) < 1)
    }
  }
#endif
