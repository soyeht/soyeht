#if os(macOS)
  import Foundation
  import SoyehtProtocol
  import Testing

  @testable import SoyehtClient

  /// A writing pane whose engine takes a while for each write, and what it is asked to count.
  @MainActor private final class CountedPane {
    let surface: WritingSurface
    /// When each count was asked for, in milliseconds.
    private(set) var asked: [Int] = []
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
      asked.append(at)
      if countTakes > .zero { try await Task.sleep(for: countTakes) }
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
  /// that is comes within the policy's time after the last of them.
  @MainActor @Test func aLongDrainIsCountedWhenItEnds() async throws {
    let pane = try CountedPane(eachWriteTakes: .milliseconds(50))
    let typed = String(repeating: "a ", count: 25)

    try pane.surface.type(typed)
    try await until { pane.words == 25 }

    #expect(pane.surface.engine.text == typed)
    #expect(pane.counts.map(\.words) == [25])
    let counted = try #require(pane.counts.first).at
    #expect(counted >= pane.written)
    // The time of the policy, and as much again for a busy machine.
    #expect(counted - pane.written <= 2 * ClientPolicy.writingCountEveryMs)
    #expect(pane.asked.count >= 2, "it is asked for during the drain too")
    for (one, next) in zip(pane.asked, pane.asked.dropFirst()) {
      #expect(next - one >= ClientPolicy.writingCountEveryMs)
    }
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
    #expect(pane.counts.count == pane.asked.count, "none was refused")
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

    try pane.surface.type(String(repeating: "a", count: 40))
    try await until { pane.surface.engine.isSettled }

    #expect(pane.surface.engine.text.count == 40)
    #expect(pane.asked.count == 1)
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
        pane.asked.count == count && !pane.client.writingCounts.isAsking("file-1")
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
#endif
