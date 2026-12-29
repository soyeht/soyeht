#if os(macOS)
  import Foundation
  import SoyehtProtocol
  import Testing

  @testable import SoyehtClient

  private let fileId = "file-1"
  private let paneId = "pane-1"

  private func writingDocument(_ file: FileDocument) -> WritingDocument {
    WritingDocument(
      file: file, kind: .text, section: .texts, sidecarRevision: "0", font: .reading_serif,
      focusMode: false, fullWidth: false)
  }

  /// One state of the file in the engine, with what it answers there.
  private struct Held: Sendable {
    let file: FileDocument
    let page: FileReadResult
    let read: JsonValue
    let save: JsonValue
    let write: JsonValue
    let structure: JsonValue

    init(
      dirty: Bool, conflicted: Bool = false, diskRevision: String = "1",
      failure: EditorSaveFailure? = nil
    ) throws {
      file = FileDocument(
        fileId: fileId, paneId: paneId, workspaceId: "workspace-1", path: "Texts/Opening.md",
        language: .markdown, revision: "1", diskRevision: diskRevision, lineCount: 1,
        byteCount: "8", dirty: dirty, conflicted: conflicted, watching: true)
      page = FileReadResult(
        file: file, source: .buffer, fromLine: 0, toLine: 1,
        lines: [EditorLine(line: 0, text: "Opening.", highlights: [])], saveFailure: failure)
      read = try .encoded(page)
      save = try .encoded(FileSaveResult(file: file))
      write = try .encoded(FileWriteResult(file: file, changedLines: [0]))
      structure = try .encoded(
        WritingStructureResult(
          document: writingDocument(file), slides: [], scenes: [], elements: [], variants: [],
          beats: [], wordCount: 1, truncated: false))
    }
  }

  /// What the fake engine holds of the file: what a read, a save and a write answer.
  private final class FakeFile: @unchecked Sendable {
    private let lock = NSLock()
    private var held: Held
    /// As the engine: a write settles a conflict by keeping the draft (ADR 0047).
    private let written: Held
    /// As the engine answers once a choice ended the conflict.
    private let chosen: Held

    init() throws {
      held = try Held(dirty: false)
      written = try Held(dirty: true)
      chosen = try Held(dirty: false, diskRevision: "2")
    }

    func set(dirty: Bool, conflicted: Bool = false, failure: EditorSaveFailure? = nil) throws {
      let next = try Held(dirty: dirty, conflicted: conflicted, failure: failure)
      lock.withLock { held = next }
    }

    var document: FileDocument { lock.withLock { held.file } }
    var page: FileReadResult { lock.withLock { held.page } }

    func answer(_ request: FakeEngineServer.Request) -> JsonValue? {
      lock.withLock {
        switch RequestMethod(rawValue: request.method) {
        case .fileRead: return held.read
        case .fileSave:
          // A choice ends the conflict, and nothing else does (ADR 0047).
          if request.params["keep"].string != nil { held = chosen }
          return held.save
        case .fileWrite:
          held = written
          return held.write
        case .writingStructure: return held.structure
        default: return .object([:])
        }
      }
    }
  }

  /// A client with one pane holding the file, connected to a fake engine through its own reader
  /// and apply loop.
  @MainActor private struct FilePane {
    let client = EngineClient(socket: "")
    let file: FakeFile
    let server: FakeEngineServer
    let wire: Wire
    let queue = IncomingQueue()
    let tasks: [Task<Void, Never>]

    init(_ mode: PaneMode) async throws {
      let file = try FakeFile()
      self.file = file
      server = try FakeEngineServer(answer: { file.answer($0) })
      wire = try await server.openedWire()
      client.channel.attach(wire)
      // Typed text is sent only while the client is connected.
      client.connected = true
      client.connectionActor = Actor(
        role: .human_local, client: "mac", deviceId: nil, paneId: nil)
      let (client, wire, queue, pending) = (client, wire, queue, client.channel.pending)
      tasks = [
        Task.detached { await EngineReader.run(wire: wire, pending: pending, queue: queue) },
        Task { await client.apply(queue, from: wire) },
      ]
      let writing = mode == .writing
      client.upsertPane(
        Pane(
          paneId: paneId, workspaceId: "workspace-1", name: "Opening", cwd: "/repo", mode: mode,
          state: .idle, source: .protocol, confidence: 1, phrase: "Opening", generation: 1,
          cols: 80, rows: 24, record: false, writingKind: writing ? .text : nil,
          writingSection: writing ? .texts : nil))
      client.acceptEditorRead(file.page)
      if writing {
        client.writingDocuments[fileId] = WritingDocumentView(
          document: writingDocument(file.document))
      }
    }

    /// A second pane, a terminal.
    func addShell() {
      client.upsertPane(
        Pane(
          paneId: "pane-2", workspaceId: "workspace-1", name: "Shell", cwd: "/repo",
          mode: .terminal, state: .idle, source: .protocol, confidence: 1, phrase: "Shell",
          generation: 1, cols: 80, rows: 24, record: false))
    }

    /// Another pane takes the selection, so that no connection reads this one for being selected.
    /// Set, not chosen: choosing also asks the engine to focus the pane and follow its terminal,
    /// which this fake does not answer.
    func selectAnotherPane() {
      addShell()
      client.selectedPaneId = "pane-2"
    }

    var state: FileState { FileState(client.editorFiles[fileId]) }

    func notices(
      offering: Set<FileNoticeAction> = FileNoticeAction.writingPane, canChoose: Bool = true
    ) -> [FileNotice] {
      client.editorFiles[fileId]?.notices(offering: offering, canChoose: canChoose) ?? []
    }

    func engineSends<Params: Encodable>(_ event: EventName, _ params: Params) throws {
      try server.push(json: [
        .object([
          "jsonrpc": .string("2.0"), "method": .string(event.rawValue),
          "params": try .encoded(params),
        ])
      ])
    }

    func engineCannotSave(_ reason: EditorSaveFailure) throws {
      try file.set(dirty: true, failure: reason)
      try engineSends(.fileSaveFailed, FileSaveFailedEvent(fileId: fileId, reason: reason))
    }

    func engineSaved(event: String) throws {
      try file.set(dirty: false)
      try engineSends(
        .fileSaved,
        FileSavedEvent(
          eventId: event, at: "2026-12-23T10:00:00Z", file: file.document,
          by: FileAuthor(
            actor: Actor(role: .human_local, client: "mac", deviceId: nil, paneId: nil),
            name: "you")))
    }

    /// The file changed on disk under a draft.
    func engineFindsAConflict() throws {
      try engineSends(
        .fileConflict,
        FileConflictEvent(
          eventId: "1", at: "2026-12-23T10:00:00Z", fileId: fileId, baseRevision: "1",
          draftRevision: "1", diskRevision: "2"))
    }

    func stop() {
      for task in tasks { task.cancel() }
      queue.finish()
      wire.close()
      server.stop()
    }
  }

  private func saveFailed(_ reason: EditorSaveFailure) -> FileNotice {
    FileNotice(
      kind: .saveFailed, text: EditorSaveStatus.text(of: reason), actions: [.saveAgain])
  }

  @MainActor @Test(arguments: [PaneMode.editor, PaneMode.writing])
  func aFailedSaveIsSaidUntilTheFileIsSaved(mode: PaneMode) async throws {
    let pane = try await FilePane(mode)
    defer { pane.stop() }
    #expect(pane.state == .saved)
    #expect(pane.notices().isEmpty)

    try pane.engineCannotSave(.full)
    try await until { pane.state == .notSaved }
    #expect(pane.notices() == [saveFailed(.full)])

    // More typing keeps it: the text is still not on the disk.
    pane.client.upsertEditor(pane.file.document)
    #expect(pane.state == .notSaved)
    #expect(pane.notices() == [saveFailed(.full)])

    // The engine's own retry succeeds.
    try pane.engineSaved(event: "1")
    try await until { pane.state == .saved }
    #expect(pane.notices().isEmpty)
  }

  @MainActor @Test(arguments: [PaneMode.editor, PaneMode.writing])
  func aFileThatIsGoneComesBackWithSaveAgain(mode: PaneMode) async throws {
    let pane = try await FilePane(mode)
    defer { pane.stop() }
    try pane.engineCannotSave(.missing)
    try await until { pane.state == .notSaved }
    #expect(pane.notices() == [saveFailed(.missing)])

    try pane.file.set(dirty: false)
    pane.client.saveEditorFileAgain(fileId)
    try await until { pane.state == .saved }
    #expect(pane.notices().isEmpty)
    #expect(pane.server.requests.contains { $0.method == RequestMethod.fileSave.rawValue })
    #expect(pane.client.problem == nil)
  }

  @MainActor @Test(arguments: [PaneMode.editor, PaneMode.writing])
  func aFileThatCannotBeReadIsAlsoLearnedFromAPage(mode: PaneMode) async throws {
    let pane = try await FilePane(mode)
    defer { pane.stop() }
    // A client that connected after the event reads the reason with the page.
    try pane.file.set(dirty: true, failure: .denied)
    try await pane.client.reloadEditorFile(fileId)
    #expect(pane.state == .notSaved)
    #expect(pane.notices() == [saveFailed(.denied)])

    try pane.file.set(dirty: false)
    try await pane.client.reloadEditorFile(fileId)
    #expect(pane.state == .saved)
    #expect(pane.notices().isEmpty)
  }

  @MainActor @Test(arguments: [PaneMode.editor, PaneMode.writing])
  func aConflictSaysItsSentenceUntilThePersonChooses(mode: PaneMode) async throws {
    let pane = try await FilePane(mode)
    defer { pane.stop() }
    try pane.file.set(dirty: true, conflicted: true)
    try pane.engineFindsAConflict()
    try await until { pane.state == .conflict }
    let sentence =
      "The file changed on disk while this draft was open. "
      + "Your draft is kept here and is not saved until you choose."
    let asked = [FileNotice(kind: .conflict, text: sentence, actions: [.keepDraft, .useDisk])]
    #expect(pane.notices() == asked)
    #expect(
      pane.notices(offering: FileNoticeAction.editorPane)
        == [FileNotice(kind: .conflict, text: sentence, actions: [.compareVersions])])
    // An engine that takes no choice: the banner says so where the choices were.
    let cannot =
      "The file changed on disk while this draft was open. Your choice was not taken. "
      + "Update Soyeht on the computer that holds this file."
    #expect(
      pane.notices(canChoose: false)
        == [FileNotice(kind: .conflict, text: cannot, actions: [])])
    #expect(
      pane.notices(offering: FileNoticeAction.editorPane, canChoose: false)
        == [FileNotice(kind: .conflict, text: cannot, actions: [.compareVersions])])
    #expect(!pane.client.offersConflictChoice)

    // The button of the banner: the disk version it was shown is the one the engine is told.
    let shown = try #require(pane.client.editorFiles[fileId]).file
    pane.client.lastOffered = [EngineCapability.conflict_choice.rawValue]
    pane.client.performFileNotice(.keepDraft, of: shown)
    try await until { pane.state == .saved }
    #expect(pane.notices().isEmpty)
    let choice = try #require(
      pane.server.requests.first { $0.method == RequestMethod.fileSave.rawValue })
    #expect(choice.params["keep"].string == "draft")
    #expect(choice.params["baseRevision"].string == "1")
    #expect(choice.params["diskRevision"].string == "2")
    #expect(pane.client.problem == nil)
  }

  @MainActor @Test func aConflictComesBeforeAFailedSaveAndNamesTheHeader() async throws {
    let pane = try await FilePane(.writing)
    defer { pane.stop() }
    try pane.engineCannotSave(.other)
    try pane.engineFindsAConflict()
    try await until { pane.state == .conflict }
    #expect(pane.notices().map(\.kind) == [.conflict, .saveFailed])
  }

  @Test func theInkPillIsOnlyForTheAnswerThatLosesNoText() {
    #expect(FileNoticeAction.allCases.filter { $0.role == .primary } == [.compareVersions])
    let offered = FileNoticeAction.editorPane.union(FileNoticeAction.writingPane)
    #expect(offered == Set(FileNoticeAction.allCases))
  }

  @MainActor @Test(arguments: [PaneMode.editor, PaneMode.writing])
  func aFailedSaveIsStillSaidAfterAReconnect(mode: PaneMode) async throws {
    let pane = try await FilePane(mode)
    defer { pane.stop() }
    pane.selectAnotherPane()
    try pane.engineCannotSave(.denied)
    try await until { pane.state == .notSaved }
    let loadKey = pane.client.writingLoadKey(paneId)
    /// The snapshot of a new connection, which holds the file and not why its save failed.
    func snapshot() throws {
      try pane.client.applyEditorSnapshot(
        ["files": [.encoded(pane.file.document)]], panes: pane.client.panes)
    }

    // Still dirty, the file keeps the reason with its page, and no pane has to read for it.
    try snapshot()
    try await pane.client.settleConnection()
    #expect(pane.state == .notSaved)
    #expect(pane.notices() == [saveFailed(.denied)])
    // A writing pane reads again for its document's structure.
    #expect(pane.client.writingLoadKey(paneId) != loadKey)

    // Saved while the connection was away: nothing failed any more.
    try pane.file.set(dirty: false)
    try snapshot()
    #expect(pane.state == .saved)
    #expect(pane.notices().isEmpty)
  }

  @MainActor @Test(arguments: [true, false])
  func aReconnectReadsAWritingPaneOnce(selected: Bool) async throws {
    let pane = try await FilePane(.writing)
    defer { pane.stop() }
    if !selected { pane.selectAnotherPane() }
    func reads() -> Int {
      pane.server.requests.filter { $0.method == RequestMethod.fileRead.rawValue }.count
    }

    // Settling the connection, then what the pane's task does once its load key changed.
    try await pane.client.settleConnection()
    await pane.client.loadWritingPaneForItsView(paneId)
    #expect(reads() == 1)

    // Only that one load is skipped.
    await pane.client.loadWritingPaneForItsView(paneId)
    #expect(reads() == 2)
  }

  @MainActor @Test(arguments: [true, false])
  func aPaneLeftWhileTheTerminalsComeBackIsStillReadOnce(askedFirst: Bool) async throws {
    let pane = try await FilePane(.writing)
    defer { pane.stop() }
    pane.client.connected = false
    pane.addShell()
    pane.client.select(paneId)
    // A paired device whose board shows the shell: the connection waits for its stream.
    let shellView = NSObject()
    pane.client.terminalPresenters.attach(shellView, paneId: "pane-2")
    let (client, file) = (pane.client, pane.file)
    let subscribe = RequestMethod.paneStreamSubscribe.rawValue
    pane.server.setAnswer { $0.method == subscribe ? nil : file.answer($0) }
    let settle = Task { try await client.settleConnection(followsEveryTerminal: false) }
    try await until { pane.server.requests.contains { $0.method == subscribe } }

    if askedFirst { await client.loadWritingPaneForItsView(paneId) }
    client.selectedPaneId = "pane-2"
    if !askedFirst { await client.loadWritingPaneForItsView(paneId) }
    let held = pane.server.requests.first { $0.method == subscribe }
    // Refused, as for a terminal that closed meanwhile: the connection goes on.
    let refusal = JsonValue.object(["code": .integer(-32000), "message": .string("Closed")])
    try pane.server.push(json: [
      .object(["jsonrpc": .string("2.0"), "id": .string(held?.id ?? ""), "error": refusal])
    ])
    try await settle.value
    #expect(pane.server.requests.filter { $0.method == RequestMethod.fileRead.rawValue }.count == 1)
    withExtendedLifetime(shellView) {}
  }

  @MainActor @Test func theHeaderNeverLooksSavedWhileTheTextIsNotOnTheDisk() throws {
    #expect(FileState(nil) == .loading)
    #expect(FileState(nil).tone == .quiet)
    var view = EditorFileView(file: try FakeFile().document)
    #expect(FileState(view) == .saved)
    #expect(FileState(view).wordWhileOffDisk == nil)
    #expect(FileState(view).tone == .quiet)

    view.file.dirty = true
    #expect(FileState(view).wordWhileOffDisk == "· unsaved")
    #expect(FileState(view).tone == .pending)

    view.saveStatus.told(.denied)
    #expect(FileState(view).wordWhileOffDisk == "· not saved")
    #expect(FileState(view).tone == .attention)

    view.file.conflicted = true
    #expect(FileState(view).wordWhileOffDisk == "· conflict")
    #expect(FileState(view).tone == .attention)
  }
#endif
