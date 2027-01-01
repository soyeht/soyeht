#if os(macOS)
  import Foundation
  import Testing
  @testable import SoyehtClient
  import SoyehtProtocol

  /// Runs against disposable daemons; never opens the installed Dev socket.
  @MainActor @Test func nativeClientReconnectsAndDrivesItsOwnShellAndEditor() async throws {
    guard let fixture = EngineFixture() else { return }
    let directory = fixture.directory
    let webHost = IntegrationWebHost()
    let client = EngineClient(socket: fixture.socketPath, webHost: webHost)
    defer { fixture.tearDown(client) }
    try await fixture.start()
    client.start()
    do { try await until { client.connected } } catch {
      Issue.record("Client connection: \(client.connectionText)")
      throw error
    }
    // The real engine offers avatars and answers `avatar.list` with an empty library.
    #expect(client.engineOffers(.avatars))
    #expect(client.avatars.avatars.isEmpty && client.avatars.bindings.isEmpty)
    try await checkPreferredHarnessSetting(client)
    try await checkEmbeddedHarnessCatalogue(client)
    try await checkCustomHarnessManagement(client)
    var screen = Data()
    client.terminalOutput = { bytes, reset in
      if reset { screen.removeAll() }
      screen.append(bytes)
    }
    let paneId = try await client.createTerminalPane(directory: directory.path)
    try await until { client.selectedPane?.pid != nil }
    #expect(client.selectedPane?.paneId == paneId)
    let pid = try #require(client.selectedPane?.pid)
    try await until { String(decoding: screen, as: UTF8.self).contains("SWIFT_READY>") }
    client.input(Data("printf 'SWIFT_CLIENT_%s\\n' READY\r".utf8))
    try await until { String(decoding: screen, as: UTF8.self).contains("SWIFT_CLIENT_READY") }
    let revisionBeforeClose = client.connectionRevision
    fixture.engine?.terminate()
    fixture.engine?.waitUntilExit()
    try await until { !client.connected }
    #expect(client.connectionText == ClientFailure.disconnected.localizedDescription)
    fixture.engine = try fixture.launch("soyeht-engine")
    try await checkPreferredHarnessAfterReconnect(client, pid: pid)
    #expect(client.connectionRevision > revisionBeforeClose)
    try await until { String(decoding: screen, as: UTF8.self).contains("SWIFT_CLIENT_READY") }
    client.stop()
    client.start()
    try await until { client.connected && client.selectedPane?.pid == pid }
    try await exerciseEditor(client, directory: directory)
    let workspaceId = try #require(client.panes.first?.workspaceId)
    let task = try await client.createTask(
      workspaceId: workspaceId, title: "Native submit", description: "Reach the engine",
      howToVerify: nil, mustNotChange: "Keep the request typed", executor: nil,
      priority: .medium, createWorktree: false, dependencies: [],
      dispatch: false)
    #expect(task.task.title == "Native submit")
    #expect(client.tasks.contains { $0.taskId == task.task.taskId })
    try await exerciseWritingRevision(client, workspaceId: workspaceId)
    let web = try await client.openWeb(workspaceId: workspaceId, url: "localhost:4173")
    let navigation = try await client.navigateWeb(paneId: web.paneId, action: .reload)
    #expect(navigation.accepted)
    let resized = try await client.resizeWeb(paneId: web.paneId, preset: .iphone15_pro)
    #expect(resized.viewport.width == 393)
    #expect(resized.viewport.height == 852)
    #expect(webHost.commands.map(\.command) == [.navigate, .resize])
    await client.closePaneSavingEdits(web.paneId)
    try await until { !client.panes.contains { $0.paneId == web.paneId } }
    await client.closePaneSavingEdits(paneId)
    try await until { client.panes.isEmpty }
  }

  @MainActor private func checkPreferredHarnessSetting(_ client: EngineClient) async throws {
    #expect(client.preferredHarnessId == nil)
    try await client.setPreferredHarness("test-agent")
    #expect(client.preferredHarnessId == "test-agent")
  }

  @MainActor private func checkPreferredHarnessAfterReconnect(
    _ client: EngineClient, pid: UInt32
  ) async throws {
    try await until {
      client.connected && client.selectedPane?.pid == pid
        && client.preferredHarnessId == "test-agent"
    }
  }

  @MainActor private func checkEmbeddedHarnessCatalogue(_ client: EngineClient) async throws {
    client.refreshHarnesses(rescan: true)
    // The catalogue lists only the five harnesses of the readiness table (ADR 0143, ADR 0192).
    try await until { client.harnesses.count == 5 }
    let ids = Set(client.harnesses.map(\.id))
    #expect(
      ids == [
        "registry.claude-acp", "registry.codex-acp", "registry.cursor", "registry.opencode",
        "registry.antigravity-acp",
      ])
  }

  @MainActor private func checkCustomHarnessManagement(_ client: EngineClient) async throws {
    let launch = HarnessLaunch(
      id: "custom.swift-client", name: "Swift client agent", command: "/usr/bin/true",
      args: [], version: "test")
    let created = try await client.createCustomHarness(launch)
    #expect(created.id == launch.id)
    #expect(client.customHarnesses.map(\.id) == [launch.id])
    #expect(client.harnesses.contains { $0.id == launch.id })
    let updated = try await client.updateCustomHarness(
      HarnessLaunch(
        id: launch.id, name: "Updated Swift client agent", command: launch.command,
        args: [], version: launch.version))
    #expect(updated.name == "Updated Swift client agent")
    #expect(client.customHarnesses.first?.name == updated.name)
    try await client.removeCustomHarness(launch.id)
    #expect(client.customHarnesses.isEmpty)
    #expect(!client.harnesses.contains { $0.id == launch.id })
  }

  @MainActor private final class IntegrationWebHost: WebHostPort {
    var commands: [WebCommandParams] = []

    func execute(_ command: WebCommandParams) async throws -> WebHostOutput {
      commands.append(command)
      switch command.command {
      case .navigate:
        return WebHostOutput(
          result: WebCommandResult(
            paneId: command.paneId, value: .object(["accepted": .bool(true)]),
            cookiesPresent: false))
      case .resize:
        return WebHostOutput(
          result: WebCommandResult(
            paneId: command.paneId,
            value: .object([
              "viewport": .object([
                "width": .integer(393), "height": .integer(852),
                "preset": .string("iphone_15_pro"), "zoomPercent": .integer(100),
              ])
            ]), cookiesPresent: false))
      default:
        throw ClientFailure.webHost(.internal_error, "Unexpected integration command.")
      }
    }
  }

  /// Puts `text` in place of the number of the sample's one line.
  private func value(_ text: String) -> [TextEdit] {
    let number = TextRange(
      start: TextPosition(line: 0, column: 12), end: TextPosition(line: 0, column: 13))
    return [TextEdit(range: number, text: text)]
  }

  @MainActor private func exerciseEditor(_ client: EngineClient, directory: URL) async throws {
    let source = directory.appendingPathComponent("sample.swift")
    try "let value = 1\n".write(to: source, atomically: true, encoding: .utf8)
    let workspaceId = try #require(client.selectedPane?.workspaceId)
    let opened = try await client.openEditorFile(
      workspaceId: workspaceId, path: "sample.swift", line: 0, column: 4)
    #expect(opened.viewport.lines.first?.text == "let value = 1")
    #expect(client.selectedPaneId == opened.pane.paneId)
    #expect(client.editorNavigationTarget?.fileId == opened.file.fileId)
    #expect(client.editorNavigationTarget?.position.line == 0)
    #expect(client.editorNavigationTarget?.position.column == 4)
    _ = try await client.writeEditorFile(
      fileId: opened.file.fileId, baseRevision: opened.file.revision,
      edits: value("2"))
    let edited = try await client.readEditorFile(
      fileId: opened.file.fileId, fromLine: 0, lineCount: 1)
    #expect(edited.lines.first?.text == "let value = 2")
    client.enqueueEditorEdits(
      fileId: opened.file.fileId,
      edits: value("3"))
    client.enqueueEditorEdits(
      fileId: opened.file.fileId,
      edits: value("4"))
    try await until { client.editorFiles[opened.file.fileId]?.file.revision == "4" }
    let queued = try await client.readEditorFile(
      fileId: opened.file.fileId, fromLine: 0, lineCount: 1)
    #expect(queued.lines.first?.text == "let value = 4")
    let undone = try await client.replayEditorHistory(opened.file.fileId, direction: .undo)
    #expect(undone.applied)
    #expect(client.editorFiles[opened.file.fileId]?.viewport?.lines.first?.text != "let value = 4")
    #expect(client.editorNavigationTarget?.position.line == 0)
    let redone = try await client.replayEditorHistory(opened.file.fileId, direction: .redo)
    #expect(redone.applied)
    #expect(redone.cursor?.column == 13)
    #expect(client.editorFiles[opened.file.fileId]?.viewport?.lines.first?.text == "let value = 4")
    try await exerciseFindAndReplace(client, fileId: opened.file.fileId)
    try await until { client.editorFiles[opened.file.fileId]?.file.dirty == false }
    let firstHistory = try await client.editorHistory(opened.file.fileId)
    let savedFour = try #require(firstHistory.items.first)
    let historical = try await client.previewEditorFile(
      fileId: opened.file.fileId, source: .history, versionId: savedFour.versionId)
    #expect(historical.lines.first?.text == "let value = 4")
    /// Over the revision the client has.
    func write(_ text: String) async throws {
      _ = try await client.writeEditorFile(
        fileId: opened.file.fileId,
        baseRevision: try #require(client.editorFiles[opened.file.fileId]?.file.revision),
        edits: value(text))
    }
    try await write("5")
    // Going back to a version is asked over the text on the screen: the new one is there first.
    try await until {
      client.editorFiles[opened.file.fileId]?.viewport?.lines.first?.text == "let value = 5"
        && client.editorFiles[opened.file.fileId]?.file.dirty == false
    }
    _ = try await client.revertEditorFile(
      opened.file.fileId, versionId: savedFour.versionId)
    try await until { client.editorFiles[opened.file.fileId]?.file.dirty == false }
    #expect(try String(contentsOf: source, encoding: .utf8) == "let value = 4\n")

    try await makeConflict(
      client, fileId: opened.file.fileId, source: source, draft: "6", disk: "7")
    let draft = try await client.previewEditorFile(fileId: opened.file.fileId, source: .draft)
    let disk = try await client.previewEditorFile(fileId: opened.file.fileId, source: .disk)
    #expect(draft.lines.first?.text == "let value = 6")
    #expect(disk.lines.first?.text == "let value = 7")
    try await client.resolveEditorConflict(keeping: .draft, of: disk.file)
    #expect(client.editorFiles[opened.file.fileId]?.file.conflicted == false)
    try await until { client.editorFiles[opened.file.fileId]?.file.dirty == false }
    #expect(try String(contentsOf: source, encoding: .utf8) == "let value = 6\n")
    try await exerciseDiskChoice(client, fileId: opened.file.fileId, source: source)
    await client.closePaneSavingEdits(opened.pane.paneId)
    try await until { !client.panes.contains { $0.paneId == opened.pane.paneId } }
  }

  /// Writes `draft` to the buffer and `disk` to `source` until the engine sees the conflict.
  /// If the test was held past autosave, the buffer became clean; retrying restores it without
  /// sleeping.
  @MainActor private func makeConflict(
    _ client: EngineClient, fileId: String, source: URL, draft: String, disk: String
  ) async throws {
    for _ in 0..<20 where client.editorFiles[fileId]?.file.conflicted != true {
      _ = try await client.writeEditorFile(
        fileId: fileId,
        baseRevision: try #require(client.editorFiles[fileId]?.file.revision),
        edits: value(draft))
      guard client.editorFiles[fileId]?.file.dirty == true else { continue }
      try "let value = \(disk)\n".write(to: source, atomically: true, encoding: .utf8)
      try await until {
        guard let file = client.editorFiles[fileId]?.file else { return false }
        return file.conflicted || !file.dirty
      }
    }
    #expect(client.editorFiles[fileId]?.file.conflicted == true)
  }

  /// A choice made on a disk text that changed again is refused with both texts kept; the
  /// next one, made on the newest, leaves the disk as it is and reads it into the pane.
  @MainActor private func exerciseDiskChoice(_ client: EngineClient, fileId: String, source: URL)
    async throws
  {
    try await makeConflict(client, fileId: fileId, source: source, draft: "8", disk: "9")
    let shown = try await client.previewEditorFile(fileId: fileId, source: .disk)
    try "let value = 0\n".write(to: source, atomically: true, encoding: .utf8)
    try await until {
      client.editorFiles[fileId]?.file.diskRevision != shown.file.diskRevision
    }
    await #expect(throws: ClientFailure.self) {
      try await client.resolveEditorConflict(keeping: .disk, of: shown.file)
    }
    #expect(client.editorFiles[fileId]?.file.conflicted == true)
    let newest = try await client.previewEditorFile(fileId: fileId, source: .disk)
    #expect(newest.lines.first?.text == "let value = 0")
    try await client.resolveEditorConflict(keeping: .disk, of: newest.file)
    #expect(client.editorFiles[fileId]?.file.conflicted == false)
    #expect(client.editorFiles[fileId]?.viewport?.lines.first?.text == "let value = 0")
    #expect(try String(contentsOf: source, encoding: .utf8) == "let value = 0\n")
  }

  /// Find runs in the engine over the whole file and selects the match;
  /// Replace All is one engine edit that a single undo reverts.
  @MainActor private func exerciseFindAndReplace(_ client: EngineClient, fileId: String)
    async throws
  {
    let query = EditorFindOptions(wholeWord: true).query("value")
    let found = try await client.findInEditorFile(
      fileId, query: query, from: TextPosition(line: 0, column: 0), direction: .next)
    #expect(found.total == 1)
    #expect(found.current?.range.start.column == 4)
    #expect(found.visible.count == 1)
    #expect(client.editorNavigationTarget?.selectionEnd?.column == 9)
    let replaced = try await client.replaceInEditorFile(
      fileId, query: query, replacement: "count", range: nil)
    #expect(replaced.replaced == 1)
    #expect(client.editorFiles[fileId]?.viewport?.lines.first?.text == "let count = 4")
    let undone = try await client.replayEditorHistory(fileId, direction: .undo)
    #expect(undone.applied)
    #expect(client.editorFiles[fileId]?.viewport?.lines.first?.text == "let value = 4")
  }

  @MainActor private func exerciseWritingRevision(
    _ client: EngineClient, workspaceId: String
  ) async throws {
    let created = try await client.createWritingDocument(
      workspaceId: workspaceId, section: .screenplays, title: "Revision Sync")
    let fileId = created.document.file.fileId
    client.enqueueEditorEdits(
      fileId: fileId,
      edits: [
        TextEdit(
          range: TextRange(
            start: TextPosition(line: 0, column: 0),
            end: TextPosition(line: 0, column: 0)),
          text: ".INT. COFFEE SHOP - DAY\n\n@BOB")
      ])

    let beats = try await client.listWritingBeats(fileId: fileId)
    #expect(beats.beats.isEmpty)
    var stale = try #require(client.writingDocuments[fileId])
    stale.document.file.revision = created.document.file.revision
    client.writingDocuments[fileId] = stale
    #expect(try await client.listWritingBeats(fileId: fileId).beats.isEmpty)
    let structure = try #require(try await client.loadWritingStructure(fileId: fileId))
    #expect(structure.scenes.map(\.heading) == ["INT. COFFEE SHOP - DAY"])
    #expect(structure.elements.map(\.kind) == [.scene_heading, .character])
    let saved = try await client.putWritingBeat(
      fileId: fileId, title: "Opening", body: "BOB enters", category: .story, order: 0,
      sceneId: structure.scenes.first?.sceneId)
    #expect(saved.beat?.title == "Opening")
    await client.closePaneSavingEdits(created.pane.paneId)
    try await until { !client.panes.contains { $0.paneId == created.pane.paneId } }
  }
#endif
