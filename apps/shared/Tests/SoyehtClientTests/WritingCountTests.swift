#if os(macOS)
  import Foundation
  import SoyehtProtocol
  import Testing

  @testable import SoyehtClient

  /// A writing pane whose engine takes a while for each write, and what it is asked to count.
  @MainActor private final class CountedPane {
    let surface: WritingSurface
    /// When each count was asked for, in milliseconds, and the words it found.
    private(set) var counts: [(at: Int, words: Int)] = []
    /// Counts of a text the engine no longer had.
    private(set) var stale = 0
    var refusal: ClientFailure?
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
        if method == .fileWrite { try await Task.sleep(for: delay) }
        return try await answer(method, params)
      }
    }

    private func count(_ params: JsonValue) async throws -> JsonValue {
      let engine = surface.engine
      guard params["revision"].string == "\(engine.revision)" else {
        stale += 1
        throw ClientFailure.remote(ErrorKind.stale_version.rawValue, "changed")
      }
      let file = try engine.page(from: 0).file
      let words = engine.text.split(whereSeparator: \.isWhitespace).count
      counts.append((WritingCount.now, words))
      while isHeld { try await Task.sleep(for: .milliseconds(5)) }
      if let refusal { throw refusal }
      return try .encoded(Self.structure(file, words: words))
    }

    private static func document(_ file: FileDocument) -> WritingDocument {
      WritingDocument(
        file: file, kind: .text, section: .texts, sidecarRevision: "0", font: .reading_serif,
        focusMode: false, fullWidth: false)
    }

    private static func structure(_ file: FileDocument, words: Int) -> WritingStructureResult {
      WritingStructureResult(
        document: document(file), slides: [], scenes: [], elements: [], variants: [], beats: [],
        wordCount: UInt32(words), truncated: false)
    }
  }

  /// The pane said "0 WORDS" for as long as its keys were still on their way.
  @MainActor @Test func aLongDrainIsCountedWhileItLasts() async throws {
    let pane = try CountedPane(eachWriteTakes: .milliseconds(50))
    let typed = String(repeating: "a ", count: 25)

    try pane.surface.type(typed)
    try await until { pane.words == 25 }

    #expect(pane.surface.engine.text == typed)
    #expect(pane.counts.count >= 2)
    #expect(pane.counts.first.map { $0.words < 25 } == true)
    #expect(pane.stale == 0)
    for (one, next) in zip(pane.counts, pane.counts.dropFirst()) {
      #expect(next.at - one.at >= ClientPolicy.writingCountEveryMs)
    }
  }

  @MainActor @Test func aCountWithNoAnswerHoldsNoKeyBack() async throws {
    let pane = try CountedPane(eachWriteTakes: .milliseconds(50))
    pane.isHeld = true

    try pane.surface.type(String(repeating: "a", count: 40))
    try await until { pane.surface.engine.isSettled }

    #expect(pane.surface.engine.text.count == 40)
    #expect(pane.counts.count == 1)
    pane.isHeld = false
    try await until { pane.words == 1 }
    #expect(pane.client.problem == nil)
  }

  @MainActor @Test func aDocumentThatPassesItsLimitsWhileItIsWrittenSaysSoOnce() async throws {
    let pane = try CountedPane(eachWriteTakes: .zero)
    pane.refusal = .remote(ErrorKind.writing_limit_exceeded.rawValue, "too long")

    try pane.surface.type("a")
    try await until { pane.client.problem != nil }
    pane.client.problem = nil
    try pane.surface.type("b")
    try await until { pane.counts.count == 2 }
    try await until { pane.client.writingCounts["file-1"]?.isAsking == false }

    #expect(pane.client.problem == nil)
    #expect(pane.client.writingDocuments["file-1"]?.structure != nil)

    pane.refusal = nil
    try pane.surface.type("c")
    try await until { pane.words == 1 }
    #expect(pane.client.writingDocuments["file-1"]?.isPastLimits == false)
  }
#endif
