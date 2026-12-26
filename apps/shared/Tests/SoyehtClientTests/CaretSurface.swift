#if os(macOS)
  import Foundation
  import SoyehtProtocol
  import Testing

  @testable import SoyehtClient

  /// A place in the file as its line and column, which can be compared.
  func place(_ position: TextPosition?) -> [UInt32]? { position.map { [$0.line, $0.column] } }

  /// The engine's side of one file: it applies writes, and answers reads from the text it then
  /// has, as `file.read` does.
  @MainActor final class TextEngine {
    let client: EngineClient
    private(set) var lines: [String]
    private(set) var revision = 1
    /// What every write, Undo and Redo is answered with, when the engine does not take it.
    var refusal: ClientFailure?
    /// The pane of the file, from the next connection on.
    var mode = PaneMode.editor
    /// Runs before a read is answered, which waits for it and fails when it throws.
    var beforeRead: ((FileReadParams) async throws -> Void)?
    private(set) var reads = 0
    /// The text of each edit it was sent, taken or not.
    private(set) var sent: [String] = []
    var history = FakeEditHistory()
    /// The Undo and Redo requests, in order.
    private(set) var replays: [RequestMethod] = []
    /// Another program wrote the file while it had a draft.
    var conflicted = false
    private var changedByOthers = false

    /// `onPhone`: the client is the iPhone's, whose Mac this engine is on.
    init(_ text: String, opened: UInt32 = 200, onPhone: Bool = false) throws {
      client =
        onPhone
        ? EngineClient(credential: try savedAccess())
        : EngineClient(socket: "/tmp/sn-editor-caret/engine.sock")
      lines = text.components(separatedBy: "\n")
      client.connected = true
      client.connectionActor = Actor(role: .human_local, client: "test")
      client.requestStub = { [weak self] method, params in
        guard let self else { throw ClientFailure.disconnected }
        if method == .fileRead {
          self.reads += 1
          try await self.beforeRead?(try params.decoded(FileReadParams.self))
        }
        guard self.client.connected else { throw ClientFailure.disconnected }
        return try self.answer(method, params)
      }
      client.acceptEditorRead(try page(from: 0, count: opened))
    }

    var text: String { lines.joined(separator: "\n") }
    var view: EditorFileView? { client.editorFiles["file-1"] }

    /// Nothing typed is on its way, and the page the client holds has all of it.
    var isSettled: Bool {
      client.editorWriteTasks["file-1"] == nil && client.editorRefreshTasks["file-1"] == nil
        && view?.viewport?.file.revision == "\(revision)"
    }

    /// The next connection after `client.disconnect()`: its snapshot, then what waited is sent.
    func connect() async throws {
      var pane =
        Pane(
          paneId: "pane-1", workspaceId: "workspace-1", name: "wide.md", cwd: "/repo",
          mode: mode, state: .idle, source: .protocol, confidence: 1, phrase: "", generation: 1,
          cols: 80, rows: 24, record: false)
      if mode == .writing {
        pane.writingKind = .text
        pane.writingSection = .texts
      }
      client.panes = [pane]
      client.connectionActor = Actor(role: .human_local, client: "test")
      try client.applyEditorSnapshot(["files": [.encoded(file)]], panes: client.panes)
      if mode == .writing {
        try client.applyWritingSnapshot(["writing": [.encoded(document)]], panes: client.panes)
      }
      try await client.settleConnection(followsEveryTerminal: false)
    }

    /// Another writer changes the text, and the client has not heard of it.
    func change(to text: String) {
      lines = text.components(separatedBy: "\n")
      revision += 1
      changedByOthers = true
    }

    /// Another program leaves only the first `count` lines.
    func truncate(to count: Int) throws { try rewrite(Array(lines.prefix(count))) }

    /// Another program writes the file, and the engine says that it changed.
    func rewrite(_ lines: [String]) throws {
      self.lines = lines
      revision += 1
      try client.applyEditorEvent(
        .fileChangedOnDisk,
        try .encoded(
          FileChangedOnDiskEvent(
            eventId: "1", at: "", fileId: "file-1", diskRevision: "\(revision)", changedLines: [])))
    }

    private var file: FileDocument {
      FileDocument(
        fileId: "file-1", paneId: "pane-1", workspaceId: "workspace-1", path: "wide.md",
        language: .markdown, revision: "\(revision)", diskRevision: conflicted ? "2" : "1",
        lineCount: UInt32(lines.count), byteCount: "\(text.utf8.count)", dirty: revision > 1,
        conflicted: conflicted, watching: true)
    }

    private var document: WritingDocument {
      WritingDocument(
        file: file, kind: .text, section: .texts, sidecarRevision: "1", font: .reading_serif,
        focusMode: false, fullWidth: false)
    }

    func page(from: UInt32, count: UInt32 = 2_000) throws -> FileReadResult {
      guard from < lines.count else {
        throw ClientFailure.remote(ErrorKind.invalid_params.rawValue, "outside the document")
      }
      let end = min(from + count, UInt32(lines.count))
      return FileReadResult(
        file: file, source: .buffer, fromLine: from, toLine: end,
        lines: (from..<end).map { EditorLine(line: $0, text: lines[Int($0)], highlights: []) })
    }

    private func answer(_ method: RequestMethod, _ params: JsonValue) throws -> JsonValue {
      switch method {
      case .fileRead:
        let asked = try params.decoded(FileReadParams.self)
        return try .encoded(try page(from: asked.fromLine, count: asked.lineCount))
      case .fileWrite:
        let write = try params.decoded(FileWriteParams.self)
        sent += write.edits.map(\.text)
        if let refusal { throw refusal }
        guard write.baseRevision == "\(revision)" else {
          #expect(changedByOthers)
          throw ClientFailure.remote(ErrorKind.stale_version.rawValue, "File revision changed")
        }
        guard write.edits.allSatisfy({ FakeEditHistory.fits($0, in: lines) }) else {
          throw ClientFailure.remote(ErrorKind.invalid_params.rawValue, "outside the document")
        }
        history.write(write.edits, to: &lines)
        revision += 1
        return try .encoded(FileWriteResult(file: file, changedLines: []))
      case .fileReplace:
        // One match, the last line that holds it, which is what the tests replace.
        let asked = try params.decoded(FileReplaceParams.self)
        let line = try #require(lines.lastIndex { $0.contains(asked.query.text) })
        let found = (lines[line] as NSString).range(of: asked.query.text)
        let range = SoyehtProtocol.TextRange(
          start: TextPosition(line: UInt32(line), column: UInt32(found.location)),
          end: TextPosition(line: UInt32(line), column: UInt32(NSMaxRange(found))))
        history.write([TextEdit(range: range, text: asked.replacement)], to: &lines)
        revision += 1
        let added = UInt32(asked.replacement.filter { $0 == "\n" }.count)
        return try .encoded(
          FileReplaceResult(
            file: file, replaced: 1, changedLines: [],
            cursor: TextPosition(line: range.start.line + added, column: 0)))
      case .fileUndo, .fileRedo:
        replays.append(method)
        let asked = try params.decoded(FileUndoParams.self)
        if let refusal { throw refusal }
        #expect(asked.baseRevision == "\(revision)")
        let cursor = history.replay(method == .fileUndo ? .undo : .redo, in: &lines)
        if cursor != nil { revision += 1 }
        return try .encoded(
          FileUndoResult(file: file, applied: cursor != nil, changedLines: [], cursor: cursor))
      case .engineStatus: return .object([:])
      case .fileFind:
        let asked = try params.decoded(FileFindParams.self)
        let found = lines.indices.first {
          $0 >= Int(asked.from.line) && lines[$0].contains(asked.query.text)
        }
        let range = found.map { line in
          SoyehtProtocol.TextRange(
            start: TextPosition(line: UInt32(line), column: 0),
            end: TextPosition(line: UInt32(line), column: UInt32(lines[line].utf16.count)))
        }
        return try .encoded(
          FileFindResult(
            revision: "\(revision)", total: found == nil ? 0 : 1,
            current: range.map { FileFindMatch(index: 0, range: $0) }, visible: []))
      case .writingStructure:
        return try .encoded(
          WritingStructureResult(
            document: document, slides: [], scenes: [], elements: [], variants: [], beats: [],
            wordCount: 0, truncated: false))
      case .writingPreferencesSet:
        return try .encoded(WritingPreferencesResult(document: document))
      default: throw ClientFailure.disconnected
      }
    }
  }

  /// What the Mac's code view does with a page, a key and a scroll (`EditorNativeViewport`), on a
  /// plain string in place of the text view.
  @MainActor final class CaretSurface {
    let engine: TextEngine
    let caret = EditorCaretKeeper()
    private let wraps: Bool
    private(set) var text = ""
    private(set) var ranges = [NSRange(location: 0, length: 0)]
    private var start: UInt32 = 0
    private var top: UInt32?
    private(set) var visibleFrom: UInt32 = 0
    private var drawn = ""
    private var drawnContent = ""
    private var drawnTo: UInt32 = 0
    /// Stands for the theme and the diagnostics: another one draws the same page again.
    var look = 0
    private(set) var drawnLook = 0
    private let pager = EditorPager()
    private var loading: Bool { pager.asking != nil }

    init(_ text: String, wraps: Bool = false) async throws {
      engine = try TextEngine(text)
      self.wraps = wraps
      listen()
      try await settle()
    }

    /// A new view of the file, as when its pane is drawn again after another tab or workspace.
    init(over engine: TextEngine) {
      (self.engine, wraps) = (engine, false)
      visibleFrom = kept?.top?.line ?? 0
      listen()
      draw()
    }

    private func listen() {
      pager.shown = { [weak self] in
        self.flatMap { surface in
          surface.engine.view.flatMap {
            EditorPager.Shown(visibleFrom: surface.visibleFrom, visibleLines: 20, of: $0)
          }
        }
      }
    }

    private var client: EngineClient { engine.client }

    /// Where the last view of the file was.
    private var kept: EditorPlace? { engine.view.flatMap { client.editorPlaces[$0.file] } }

    /// The caret's place in the file, as the status bar shows it.
    var position: [UInt32]? { place(currentPosition) }

    private var currentPosition: TextPosition? { caret.away ?? position(ranges[0].location) }

    /// The first and the last end of the selection in the file.
    var selection: [[UInt32]] {
      [ranges[0].location, NSMaxRange(ranges[0])].compactMap { place(position($0)) }
    }

    private func position(_ offset: Int) -> TextPosition? {
      EditorEditing.textPosition(text: text, viewportStartLine: start, utf16Offset: offset)
    }

    func draw() {
      guard let view = engine.view, let page = view.viewport else { return }
      caret.follow("file-1", in: client)
      pager.follow("file-1", in: client)
      let content = "\(view.pageIdentity):\(look)"
      let drawing = caret.drawing(
        of: view.pageRead, isOnScreen: drawnContent == content && drawnTo == page.toLine)
      if drawing == .keepsText { return }
      pager.drew(page)
      let target = client.editorPlaces.jump(client.editorNavigationTarget, in: page.file)
      top =
        wraps
        ? page.fromLine
        : EditorDisplayWindow.top(
          pageFrom: page.fromLine, pageTo: page.toLine, current: top, visibleFrom: visibleFrom,
          required: [
            target?.position.line,
            text.isEmpty ? kept?.firstSelectedLine : currentPosition?.line,
          ].compactMap { $0 }.min())
      let shown = EditorDisplayWindow.viewport(page, top: top ?? 0)
      let identity = "\(content):\(shown.fromLine):\(shown.toLine)"
      if identity != drawn {
        ranges = caret.selections(
          in: shown, previous: ranges, text: text, from: start, lineMove: view.lineMove)
        (text, start, drawn) = (EditorEditing.viewportText(shown.lines), shown.fromLine, identity)
        (drawnContent, drawnTo, drawnLook) = (content, page.toLine, look)
      }
      if drawing == .draws, let target, let range = EditorViewportPaging.landing(target, in: shown)
      {
        client.editorPlaces.land(target, in: page.file)
        ranges = [range]
        caret.landed(on: position(range.location)?.line)
        let line = position(target.revealed(in: range).location)?.line ?? 0
        visibleFrom = line > 10 ? line - 10 : 0
      }
      visibleFrom = min(visibleFrom, page.file.lineCount - 1)
      pager.needsPage()
      remember()
    }

    private func remember() {
      guard let file = engine.view?.file else { return }
      client.editorPlaces.select(
        caret.away == nil ? ranges : [], caret: currentPosition, in: file
      ) { self.position($0) }
      client.editorPlaces.scroll(
        to: EditorPlace.Top(
          y: Double(visibleFrom), left: 0, in: EditorWrapLayout(text: text, columns: nil),
          fromLine: start, lineHeight: 1), in: file)
    }

    private func select(_ range: NSRange) {
      ranges = [range]
      caret.placed(on: position(range.location)?.line)
      remember()
    }

    /// Selects `count` characters from the caret on, as a drag does.
    func extend(by count: Int) {
      select(NSRange(location: ranges[0].location, length: count))
    }

    func scroll(to line: UInt32) {
      visibleFrom = line
      draw()
    }

    /// Puts the caret there, as a click, an arrow key or Command-Down does; the end without
    /// `column`.
    func click(line: Int, column: Int = .max) throws {
      let page = try #require(engine.view?.viewport)
      let place = TextPosition(line: UInt32(line), column: UInt32(clamping: column))
      let held = EditorDisplayWindow.viewport(page, top: start)
      select(
        NSRange(
          location: try #require(EditorViewportPaging.localOffset(place, in: held)), length: 0))
    }

    /// Keys, one after the other.
    func type(_ keys: String) {
      for key in keys { press { $0.insertion(String(key)) } }
    }

    func paste(_ string: String) {
      press {
        EditorEditing.verbatimPlan(
          text: $0.text, viewportStartLine: $0.start, ranges: $0.ranges, strings: [string])
      }
    }

    func backspace() {
      press {
        EditorEditing.deletionPlan(
          text: $0.text, viewportStartLine: $0.start, ranges: $0.ranges, backward: true,
          language: .markdown)
      }
    }

    /// The Down arrow.
    func moveDown() {
      if !caret.movesOnPage("moveDown:"), caret.holds({ [weak self] in self?.moveDown() }) {
        return
      }
      guard let place = position(ranges[0].location), let page = engine.view?.viewport,
        let offset = EditorViewportPaging.localOffset(
          TextPosition(line: place.line + 1, column: place.column),
          in: EditorDisplayWindow.viewport(page, top: start))
      else { return }
      select(NSRange(location: offset, length: 0))
    }

    /// Shift+Command+Down.
    func selectToEnd() {
      if EditorCaretKeeper.startsFromCaret("moveToEndOfDocumentAndModifySelection:"),
        caret.holds({ [weak self] in self?.selectToEnd() })
      {
        return
      }
      EditorDocumentBoundary.end.move(
        client, from: engine.view?.viewport, shift: true,
        { ranges[0].length = text.utf16.count - ranges[0].location },
        {
          guard let start = position(ranges[0].location),
            let end = position(NSMaxRange(ranges[0]))
          else { return nil }
          return SoyehtProtocol.TextRange(start: start, end: end)
        })
    }

    private func insertion(_ key: String) -> EditorInputPlan? {
      EditorEditing.insertionPlan(
        text: text, viewportStartLine: start, ranges: ranges, inserted: key, language: .markdown)
    }

    private func press(_ key: @escaping @MainActor (CaretSurface) -> EditorInputPlan?) {
      guard engine.view?.takesEdits == true, !caret.holds({ [weak self] in self?.press(key) }),
        let plan = key(self)
      else { return }
      caret.edited()
      client.enqueueEditorEdits(fileId: "file-1", edits: plan.edits)
      text = EditorEditing.applying(plan.replacements, to: text)
      ranges = plan.selections
      remember()
    }

    /// Draws until every key is written, the reload it is owed is drawn and the view has its page.
    func settle(revision: Int? = nil) async throws {
      try await until {
        draw()
        return engine.isSettled && !loading && engine.revision >= revision ?? 1
      }
      draw()
    }
  }

  func numberedLines(_ count: Int) -> String {
    (1...count).map { "line \($0)" }.joined(separator: "\n")
  }
#endif
