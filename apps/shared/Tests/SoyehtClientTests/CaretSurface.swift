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
    let client = EngineClient(socket: "/tmp/sn-editor-caret/engine.sock")
    private(set) var lines: [String]
    private(set) var revision = 1
    /// What every write is answered with, when the engine does not take it.
    var refusal: ClientFailure?
    /// Runs before a read is answered, which waits for it and fails when it throws.
    var beforeRead: ((FileReadParams) async throws -> Void)?
    private(set) var reads = 0
    /// Another program wrote the file while it had a draft.
    var conflicted = false
    private var changedByOthers = false

    init(_ text: String, opened: UInt32 = 200) throws {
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
      client.panes = [
        Pane(
          paneId: "pane-1", workspaceId: "workspace-1", name: "wide.md", cwd: "/repo",
          mode: .editor, state: .idle, source: .protocol, confidence: 1, phrase: "", generation: 1,
          cols: 80, rows: 24, record: false)
      ]
      client.connectionActor = Actor(role: .human_local, client: "test")
      try client.applyEditorSnapshot(["files": [.encoded(file)]], panes: client.panes)
      try await client.settleConnection(followsEveryTerminal: false)
    }

    /// Another writer changes the text, and the client has not heard of it.
    func change(to text: String) {
      lines = text.components(separatedBy: "\n")
      revision += 1
      changedByOthers = true
    }

    /// Another program leaves only the first `count` lines, and the engine says the file changed.
    func truncate(to count: Int) throws {
      lines = Array(lines.prefix(count))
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
        if let refusal { throw refusal }
        guard write.baseRevision == "\(revision)" else {
          #expect(changedByOthers)
          throw ClientFailure.remote(ErrorKind.stale_version.rawValue, "File revision changed")
        }
        for edit in write.edits.reversed() { apply(edit) }
        revision += 1
        return try .encoded(FileWriteResult(file: file, changedLines: []))
      case .engineStatus: return .object([:])
      default: throw ClientFailure.disconnected
      }
    }

    private func apply(_ edit: TextEdit) {
      let (start, end) = (edit.range.start, edit.range.end)
      let head = (lines[Int(start.line)] as NSString).substring(to: Int(start.column))
      let tail = (lines[Int(end.line)] as NSString).substring(from: Int(end.column))
      lines.replaceSubrange(
        Int(start.line)...Int(end.line),
        with: (head + edit.text + tail).components(separatedBy: "\n"))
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
    private var loading = false

    init(_ text: String, wraps: Bool = false) async throws {
      engine = try TextEngine(text)
      self.wraps = wraps
      try await settle()
    }

    /// A new view of the file, as when its pane is drawn again after another tab or workspace.
    init(over engine: TextEngine) {
      (self.engine, wraps) = (engine, false)
      visibleFrom = kept?.top?.line ?? 0
      draw()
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
      let content = "\(view.pageIdentity):\(look)"
      let drawing = caret.drawing(
        of: view.pageRead, isOnScreen: drawnContent == content && drawnTo == page.toLine)
      if drawing == .keepsText { return }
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
      readAhead(view, page)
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

    private func readAhead(_ view: EditorFileView, _ page: FileReadResult) {
      visibleFrom = min(visibleFrom, page.file.lineCount - 1)
      guard !loading, client.readsEditorPages("file-1"),
        let from = EditorViewportPaging.requestedStart(
          visibleFrom: visibleFrom, visibleLines: 20, loadedFrom: page.fromLine,
          loadedTo: page.toLine, totalLines: page.file.lineCount,
          askedLines: view.viewportRequestedLines)
      else { return }
      loading = true
      Task {
        defer { loading = false }
        try await client.loadEditorViewport(
          fileId: "file-1", fromLine: from, scrolledOn: view.pageRead)
      }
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
