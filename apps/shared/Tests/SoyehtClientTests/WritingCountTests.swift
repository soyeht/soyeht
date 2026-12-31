#if os(macOS)
  import Foundation
  import SoyehtProtocol
  import Testing

  @testable import SoyehtClient

  /// A writing pane whose engine takes a while for each write, and what it is asked to count.
  @MainActor private final class CountedPane {
    let surface: WritingSurface
    /// How many counts were asked for.
    private(set) var asked = 0
    /// When each count that has an answer was asked for, and the words it found.
    private(set) var counts: [(at: Int, words: Int)] = []
    /// When the engine took the last write.
    private(set) var written = 0
    var refusal: ClientFailure?
    /// How long the engine counts.
    var countTakes = Duration.milliseconds(5)
    /// Holds the answers of the counts.
    var isHeld = false

    var client: EngineClient { surface.engine.client }
    var words: UInt32? { client.writingDocuments["file-1"]?.structure?.wordCount }

    init(eachWriteTakes delay: Duration) throws {
      surface = try WritingSurface("", .text)
      let file = try #require(surface.engine.view?.file)
      client.writingDocuments["file-1"] = WritingDocumentView(
        document: Self.document(file), structure: Self.structure(file, words: 0))
      let answer = try #require(client.requestStub)
      client.requestStub = { [weak self] method, params in
        guard let self else { throw ClientFailure.disconnected }
        if method == .writingStructure { return try await self.count(params) }
        // The engine has the text of a write before its answer is here.
        let result = try await answer(method, params)
        if method == .fileWrite {
          written = WritingCounts.now
          try await Task.sleep(for: delay)
        }
        return result
      }
    }

    /// The engine counts beside its writes, and has no answer when one came before it was done.
    private func count(_ params: JsonValue) async throws -> JsonValue {
      let engine = surface.engine
      let at = WritingCounts.now
      asked += 1
      if countTakes > .zero {
        let revision = engine.revision
        if client.hasUnacknowledgedEdits("file-1") {
          try await until {
            engine.revision != revision || !self.client.hasUnacknowledgedEdits("file-1")
          }
        }
      }
      while isHeld { try await Task.sleep(for: .milliseconds(5)) }
      guard params["revision"].string == "\(engine.revision)" else {
        throw ClientFailure.remote(ErrorKind.stale_version.rawValue, "changed")
      }
      if let refusal { throw refusal }
      let file = try engine.page(from: 0).file
      let words = engine.text.split(whereSeparator: \.isWhitespace).count
      counts.append((at, words))
      return try .encoded(Self.structure(file, words: words))
    }

    private static func document(_ file: FileDocument) -> WritingDocument {
      WritingDocument(
        file: file, kind: .screenplay, section: .screenplays, sidecarRevision: "0",
        font: .reading_serif,
        focusMode: false, fullWidth: false)
    }

    private static func structure(_ file: FileDocument, words: Int) -> WritingStructureResult {
      WritingStructureResult(
        document: document(file), slides: [], scenes: [], elements: [], variants: [], beats: [],
        wordCount: UInt32(words), truncated: false)
    }
  }

  /// No key waits for a count, so none is of the text while keys are still on their way. The one
  /// that is comes after the last of them. How often one is asked for is in the shared vector.
  @MainActor @Test func aLongDrainIsCountedWhenItEnds() async throws {
    let pane = try CountedPane(eachWriteTakes: .milliseconds(50))
    let typed = String(repeating: "a ", count: 25)

    try pane.surface.type(typed)
    try await until { pane.words == 25 }

    #expect(pane.surface.engine.text == typed)
    #expect(pane.counts.map(\.words) == [25])
    let counted = try #require(pane.counts.first).at
    #expect(counted >= pane.written)
    #expect(pane.asked >= 2, "it is asked for during the drain too")
  }

  /// The count goes before the next write, so a text that is counted before that comes has a count
  /// while the drain lasts.
  @MainActor @Test func aTextThatIsCountedAtOnceIsCountedDuringADrain() async throws {
    let pane = try CountedPane(eachWriteTakes: .milliseconds(50))
    pane.countTakes = .zero

    try pane.surface.type(String(repeating: "a ", count: 25))
    try await until { pane.words == 25 }

    #expect(pane.counts.count >= 2)
    #expect(pane.counts.first.map { $0.words < 25 } == true)
    #expect(pane.counts.count == pane.asked, "none was refused")
  }

  /// Every key is answered before the next one: the count follows the writing.
  @MainActor @Test func steadyTypingIsCountedWhileItLasts() async throws {
    let pane = try CountedPane(eachWriteTakes: .zero)
    while pane.counts.count < 2, pane.surface.source.utf16.count < 400 {
      try pane.surface.type("a ")
      try await until { !pane.client.hasUnacknowledgedEdits("file-1") }
      try await Task.sleep(for: .milliseconds(50))
    }
    #expect(pane.counts.count == 2)
    #expect(pane.words.map { $0 > 0 } == true)
  }

  @MainActor @Test func aCountWithNoAnswerHoldsNoKeyBack() async throws {
    let pane = try CountedPane(eachWriteTakes: .milliseconds(50))
    pane.isHeld = true

    try pane.surface.type(String(repeating: "a", count: 25))
    try await until { pane.surface.engine.isSettled }

    #expect(pane.surface.engine.text.count == 25)
    #expect(pane.asked == 1)
    pane.isHeld = false
    try await until { pane.words == 1 }
    #expect(pane.client.problem == nil)
  }

  /// The page stays, with the reason under it: no alert, now or after a later pause.
  @MainActor @Test func aDocumentThatPassesItsLimitsWhileItIsWrittenSaysSoUnderItsPage()
    async throws
  {
    let pane = try CountedPane(eachWriteTakes: .zero)
    pane.refusal = .remote(ErrorKind.writing_limit_exceeded.rawValue, "too long")
    func footnote() -> String? {
      WritingDisplayText.footnote(
        pane.surface.engine.view?.viewport, of: pane.client.writingDocuments["file-1"])
    }

    for (key, count) in [("a", 1), ("b", 2)] {
      try pane.surface.type(key)
      try await until {
        pane.asked == count && !pane.client.writingCounts.isAsking("file-1")
      }
      #expect(pane.client.problem == nil)
      #expect(pane.client.writingDocuments["file-1"]?.structure != nil)
      #expect(footnote() == WritingDisplayText.pastLimits(.screenplay, isOpen: true))
    }

    pane.refusal = nil
    try pane.surface.type("c")
    try await until { pane.words == 1 }
    #expect(footnote() == nil)
  }

  /// An agent goes on writing while a pane opens: its count comes later, and nothing is said.
  @MainActor @Test func aPaneThatOpensOnAChangingTextIsCountedAfterwards() async throws {
    let pane = try CountedPane(eachWriteTakes: .zero)
    let document = try #require(pane.client.writingDocuments["file-1"]?.document)
    pane.client.writingDocuments["file-1"] = WritingDocumentView(document: document)
    pane.refusal = .remote(ErrorKind.stale_version.rawValue, "changed")

    #expect(try await pane.client.loadWritingStructure(fileId: "file-1") == nil)
    #expect(pane.client.problem == nil)
    pane.refusal = nil
    try await until { pane.words != nil }
  }

  /// When a deferred initial structure load fails, a screenplay pane moves to failed instead of
  /// staying stuck on loading.
  @MainActor @Test func deferredStructureFailureStopsScreenplayFromStayingLoading() async throws {
    let pane = try CountedPane(eachWriteTakes: .zero)
    let doc = try #require(pane.client.writingDocuments["file-1"]?.document)
    pane.client.writingDocuments["file-1"] = WritingDocumentView(document: doc)
    pane.refusal = .remote(ErrorKind.stale_version.rawValue, "changed")

    await pane.client.loadShownWritingPane(doc.file.paneId)
    #expect(pane.client.writingPaneLoad(doc.file.paneId) == .loading)

    pane.refusal = .remote(ErrorKind.internal_error.rawValue, "Writing structure timed out")
    try await until {
      if case .failed = pane.client.writingPaneLoad(doc.file.paneId) { return true }
      return false
    }
    guard case .failed(let reason) = pane.client.writingPaneLoad(doc.file.paneId) else {
      Issue.record("expected failed pane load")
      return
    }
    #expect(reason.contains("Writing structure timed out"))
  }
#endif
