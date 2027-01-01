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

  private func sectionEntry(_ path: String, title: String) -> WritingSectionEntry {
    WritingSectionEntry(
      path: path, title: title, kind: .text, section: .texts, modifiedAt: "", byteCount: "10")
  }

  @Test func sectionListDropsStaleWorkspaceAnswersAndClearsEntriesOnWorkspaceSwitch() throws {
    var state = WritingSectionListState()

    // Workspace A loads [A1] with a next page cursor.
    let loadA = state.startReload(workspaceId: "wA", section: .texts)
    let loadedA = state.finish(
      loadA,
      with: WritingSectionListResult(
        entries: [sectionEntry("texts/a1.md", title: "A1")], nextCursor: "c1"))
    #expect(loadedA)
    #expect(state.entries(for: "wA", section: .texts).map(\.path) == ["texts/a1.md"])

    // User starts Load more in Workspace A, then switches to Workspace B.
    let startedMoreA = state.startLoadMore(workspaceId: "wA", section: .texts)
    let moreA = try #require(startedMoreA)
    #expect(moreA.cursor == "c1")
    // Before reload runs for B, A's entries are not exposed for B.
    #expect(state.entries(for: "wB", section: .texts).isEmpty)

    let loadB = state.startReload(workspaceId: "wB", section: .texts)
    #expect(state.entries(for: "wB", section: .texts).isEmpty)
    #expect(state.nextCursor(for: "wB", section: .texts) == nil)

    // Workspace B fails: entries are empty, so failure is shown instead of A's stale entries.
    let failB = state.fail(loadB, reason: "offline")
    #expect(!failB)
    #expect(state.failure(for: "wB", section: .texts) == "offline")
    #expect(state.entries(for: "wB", section: .texts).isEmpty)

    // Late loadMore answer from Workspace A changes nothing.
    let staleMoreA = state.finish(
      moreA.request,
      with: WritingSectionListResult(
        entries: [sectionEntry("texts/a2.md", title: "A2")], nextCursor: nil))
    #expect(!staleMoreA)
    #expect(state.entries(for: "wB", section: .texts).isEmpty)
    #expect(state.failure(for: "wB", section: .texts) == "offline")

    // Retry on Workspace B, superseded by another reload: older answer/failure changes nothing.
    let retryB1 = state.startReload(workspaceId: "wB", section: .texts)
    let retryB2 = state.startReload(workspaceId: "wB", section: .texts)
    let loadedB2 = state.finish(
      retryB2,
      with: WritingSectionListResult(
        entries: [sectionEntry("texts/b1.md", title: "B1")], nextCursor: nil))
    #expect(loadedB2)
    let staleFailB1 = state.fail(retryB1, reason: "stale")
    #expect(!staleFailB1)
    #expect(state.entries(for: "wB", section: .texts).map(\.path) == ["texts/b1.md"])
    #expect(state.failure(for: "wB", section: .texts) == nil)
  }

  @MainActor @Test func writingPageReadIgnoresClosedPaneAndNewerViewportTurn() async throws {
    let text = try TextEngine(numberedLines(6_000), opened: 2_000)
    let client = text.client
    let file = try #require(text.view?.file)
    let (fileId, paneId) = (file.fileId, file.paneId)
    client.writingDocuments[fileId] = WritingDocumentView(
      document: WritingDocument(
        file: file, kind: .text, section: .texts, sidecarRevision: "1",
        font: .reading_serif, focusMode: false, fullWidth: false))

    // A scroll and pending reload overtake an in-flight readWritingPage.
    let scrollGate = HeldGate()
    var firstReadHeld = false
    text.beforeRead = { _ in
      guard !firstReadHeld else { return }
      firstReadHeld = true
      await scrollGate.wait()
    }
    let staleReload = Task { await client.loadShownWritingPane(paneId) }
    try await waitUntil { firstReadHeld }

    try await client.loadEditorViewport(fileId: fileId, fromLine: 4_500)
    #expect(client.editorFiles[fileId]?.viewport?.fromLine == 4_500)
    client.scheduleEditorReload(fileId)
    let reloadGen = client.editorRefreshGeneration[fileId]

    await scrollGate.open()
    await staleReload.value
    #expect(client.editorFiles[fileId]?.viewport?.fromLine == 4_500)
    #expect(client.editorRefreshGeneration[fileId] == reloadGen)
    client.invalidateEditorRefresh(fileId)

    // Closing the pane while readWritingPage is in flight never resurrects editorFiles.
    let closeGate = HeldGate()
    var closeReadHeld = false
    text.beforeRead = { _ in
      closeReadHeld = true
      await closeGate.wait()
    }
    let closingReload = Task { await client.loadShownWritingPane(paneId) }
    try await waitUntil { closeReadHeld }

    client.discardEditorPane(paneId)
    client.discardWritingPane(paneId)
    #expect(client.editorFiles[fileId] == nil)

    await closeGate.open()
    await closingReload.value
    #expect(client.editorFiles[fileId] == nil)
  }
#endif
