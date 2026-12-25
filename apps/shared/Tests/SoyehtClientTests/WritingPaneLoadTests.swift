#if os(macOS)
  import Foundation
  import SoyehtProtocol
  import Testing

  @testable import SoyehtClient

  /// An engine with one screenplay whose text it can refuse to read.
  @MainActor private final class ScreenplayEngine {
    let client = EngineClient(socket: "/tmp/sn-writing-load/engine.sock")
    let text: TextEngine
    var failure: ClientFailure? = .remote(ErrorKind.not_found.rawValue, "the file is gone")
    private(set) var reads = 0

    init() throws {
      text = try TextEngine("INT. ROOM")
      let file = try #require(text.view?.file)
      client.panes = [
        Pane(
          paneId: "pane-1", workspaceId: "workspace-1", name: "Room", cwd: "/repo", mode: .writing,
          state: .idle, source: .protocol, confidence: 1, phrase: "", generation: 1, cols: 80,
          rows: 24, record: false, writingKind: .screenplay, writingSection: .screenplays)
      ]
      client.selectedPaneId = "pane-1"
      client.connectionActor = Actor(role: .human_local, client: "test")
      client.writingDocuments["file-1"] = WritingDocumentView(
        document: WritingDocument(
          file: file, kind: .screenplay, section: .screenplays, sidecarRevision: "1",
          font: .reading_serif, focusMode: false, fullWidth: false))
      client.requestStub = { [unowned self] method, _ in
        guard method == .fileRead else {
          // Past its limits a screenplay has no structure, and the pane says so.
          throw ClientFailure.remote(ErrorKind.writing_limit_exceeded.rawValue, "too many")
        }
        reads += 1
        if let failure { throw failure }
        return try .encoded(text.page(from: 0))
      }
    }

    var load: EditorPaneLoad { client.writingPaneLoad("pane-1") }
  }

  /// The document is of the selected pane: its failed read is no reason to end the connection,
  /// which would come back to the same pane and end again.
  @MainActor @Test func aConnectionStaysWhenTheSelectedDocumentCannotBeRead() async throws {
    let engine = try ScreenplayEngine()
    #expect(engine.load == .loading)

    try await engine.client.settleConnection(followsEveryTerminal: false)

    #expect(engine.client.connected)
    #expect(engine.reads == 1)
    guard case .failed(let reason) = engine.load else {
      Issue.record("expected a failure, got \(engine.load)")
      return
    }
    #expect(reason.contains("the file is gone"))
    #expect(engine.client.problem == nil)
  }

  @MainActor @Test func aDocumentThatCouldNotBeReadIsThereAfterARetry() async throws {
    let engine = try ScreenplayEngine()
    await engine.client.loadWritingPaneForItsView("pane-1")
    guard case .failed = engine.load else {
      Issue.record("expected a failure, got \(engine.load)")
      return
    }

    engine.failure = nil
    await engine.client.loadShownWritingPane("pane-1")
    #expect(engine.load == .ready)

    #expect(engine.client.problem == nil)

    // A later read that fails takes nothing away, so the app says it.
    engine.failure = .remote(ErrorKind.not_found.rawValue, "the file is gone")
    await engine.client.loadShownWritingPane("pane-1")
    #expect(engine.load == .ready)
    #expect(engine.client.problem?.contains("the file is gone") == true)

    // The app says a lost connection itself.
    engine.client.problem = nil
    engine.failure = .disconnected
    await engine.client.loadShownWritingPane("pane-1")
    #expect(engine.client.problem == nil)
  }

  @MainActor @Test(arguments: [true, false])
  func aFailureIsNotCarriedIntoTheNextConnection(paneStays: Bool) async throws {
    let engine = try ScreenplayEngine()
    await engine.client.loadShownWritingPane("pane-1")
    #expect(engine.client.loadFailure(.writingPane(paneId: "pane-1")) != nil)

    try engine.client.applyWritingSnapshot([:], panes: paneStays ? engine.client.panes : [])
    #expect(engine.load == .loading)
  }
#endif
