#if os(macOS)
  import Foundation
  import SoyehtProtocol
  import Testing

  @testable import SoyehtClient

  // A page of the code pane that ends the document is shorter than was asked for because the
  // document ends there. Taken for a page the engine cut, the reload after an Undo, a Redo or a
  // Replace All would start near the caret and drop the lines above it.

  /// An engine with `text`, whose page was read as the code pane reads one.
  @MainActor private func opened(_ text: String) async throws -> TextEngine {
    let engine = try TextEngine(text)
    try await engine.client.loadEditorViewport(fileId: "file-1", fromLine: 0)
    return engine
  }

  @MainActor private func shown(_ engine: TextEngine) -> [String] {
    engine.view?.viewport?.lines.map(\.text) ?? []
  }

  @MainActor private func write(
    _ text: String, from start: TextPosition, to end: TextPosition, in engine: TextEngine
  ) async throws {
    let edit = TextEdit(range: .init(start: start, end: end), text: text)
    engine.client.enqueueEditorEdits(fileId: "file-1", edits: [edit])
    try await until { engine.isSettled }
  }

  @MainActor @Test func theCodePaneShowsEveryLineAfterAnUndoAndARedoThatAddLines() async throws {
    let engine = try await opened("one\ntwo\nthree")
    let (first, last) = (TextPosition(line: 0, column: 3), TextPosition(line: 2, column: 5))
    try await write("", from: first, to: last, in: engine)
    #expect(shown(engine) == ["one"])

    _ = try await engine.client.replayEditorHistory("file-1", direction: .undo)
    #expect(shown(engine) == ["one", "two", "three"])

    engine.history.pause()
    try await write("", from: first, to: last, in: engine)
    _ = try await engine.client.replayEditorHistory("file-1", direction: .undo)
    _ = try await engine.client.replayEditorHistory("file-1", direction: .redo)
    #expect(shown(engine) == ["one"])

    let grown = try await opened("one")
    try await write("\ntwo\nthree", from: first, to: first, in: grown)
    _ = try await grown.client.replayEditorHistory("file-1", direction: .undo)
    _ = try await grown.client.replayEditorHistory("file-1", direction: .redo)
    #expect(shown(grown) == ["one", "two", "three"])
  }

  @MainActor @Test func theCodePaneShowsEveryLineAfterAReplaceAllThatAddsLines() async throws {
    let engine = try await opened("top\nx")

    let query = FileFindQuery(text: "x", caseSensitive: true, wholeWord: false, regex: false)
    _ = try await engine.client.replaceInEditorFile(
      "file-1", query: query, replacement: "a\nb\nc", range: nil)

    #expect(shown(engine) == ["top", "a", "b", "c"])
  }

  @MainActor @Test func aRedoOfNothingRightAfterAWriteStillReadsThePage() async throws {
    let engine = try await opened("one")
    let end = TextPosition(line: 0, column: 3)
    let edit = TextEdit(range: .init(start: end, end: end), text: "!")
    engine.client.enqueueEditorEdits(fileId: "file-1", edits: [edit])

    let result = try await engine.client.replayEditorHistory("file-1", direction: .redo)
    #expect(!result.applied)
    try await until { shown(engine) == ["one!"] }
  }
#endif
