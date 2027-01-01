#if os(macOS)
  import SoyehtProtocol
  import Testing

  @testable import SoyehtClient

  // The type the code pane and the writing panes page through.

  /// A view of 20 lines, which draws the page of the client only when told to.
  @MainActor private final class PagedView {
    let engine: TextEngine
    let pager = EditorPager()
    var visibleFrom: UInt32 = 0
    private var drawn: EditorFileView?

    init(_ lines: Int = 9_000) throws {
      engine = try TextEngine(numberedLines(lines), opened: 2_000)
      pager.follow("file-1", in: engine.client)
      pager.shown = { [weak self] in
        guard let self, let drawn else { return nil }
        return .init(visibleFrom: visibleFrom, visibleLines: 20, of: drawn)
      }
      draw()
    }

    var page: [UInt32]? { drawn?.viewport.map { [$0.fromLine, $0.toLine] } }

    func draw() {
      drawn = engine.view
      if let page = drawn?.viewport { pager.drew(page) }
      pager.needsPage()
    }

    func scroll(to line: UInt32) {
      visibleFrom = line
      pager.needsPage()
    }

    func letRun() async { for _ in 0..<200 { await Task.yield() } }
  }

  /// A view that was scrolled near the end of its page, and the read of the page it needs, held.
  @MainActor private func pageOnItsWay() async throws -> (PagedView, HeldRead) {
    let (view, read) = (try PagedView(), HeldRead())
    view.engine.beforeRead = { _ in try await read.hold() }
    view.scroll(to: 1_900)
    try await until { read.isAsked }
    return (view, read)
  }

  @MainActor @Test func aPageIsReadOnceWhileTheViewScrolls() async throws {
    let view = try PagedView()
    let read = HeldRead()
    view.engine.beforeRead = { _ in try await read.hold() }
    for line in stride(from: UInt32(1_900), to: 1_980, by: 10) { view.scroll(to: line) }
    try await until { read.isAsked }
    #expect(view.engine.reads == 1)
    read.resume()
    try await until { view.pager.asking == nil }
    view.draw()
    #expect(view.page == [1_400, 3_400])
    await view.letRun()
    #expect(view.engine.reads == 1)
  }

  /// The view scrolled on while its page was read. Another is asked for when that page is drawn.
  @MainActor @Test func theNextPageIsAskedForWhenTheOneOnItsWayIsDrawn() async throws {
    let (view, read) = try await pageOnItsWay()
    view.scroll(to: 6_000)
    view.engine.beforeRead = nil
    read.resume()
    try await until { view.pager.asking == nil }
    await view.letRun()
    #expect(view.engine.reads == 1, "the page that came is not drawn")
    view.draw()
    try await until { view.pager.asking == nil }
    view.draw()
    #expect(view.page == [5_500, 7_500])
    await view.letRun()
    #expect(view.engine.reads == 2)
  }

  /// The message of a failure draws the view again, which must not ask again.
  @MainActor @Test func aPageThatFailedIsNotAskedForAgainInTheSamePlace() async throws {
    let view = try PagedView()
    view.engine.beforeRead = { _ in throw ClientFailure.remote("internal_error", "no") }
    view.scroll(to: 1_900)
    try await until { view.pager.asking == nil }
    #expect(view.engine.client.problem != nil)
    for _ in 0..<5 {
      view.draw()
      await view.letRun()
    }
    #expect(view.engine.reads == 1)

    view.engine.beforeRead = nil
    view.scroll(to: 1_901)
    try await until { view.pager.asking == nil }
    view.draw()
    #expect(view.page == [1_401, 3_401])
  }

  @MainActor @Test func theEndOfAReadForAnotherFileChangesNothing() async throws {
    let (view, read) = try await pageOnItsWay()
    view.pager.follow("file-2", in: view.engine.client)
    var asked: [UInt32] = []
    view.pager.onRequest = { asked.append($0) }
    view.pager.needsPage()
    read.resume()
    await view.letRun()
    #expect(asked == [1_400])
    #expect(view.pager.asking == 1_400)
  }

  /// A page cut short before the view is followed by the page at the view, and then settles.
  @MainActor @Test func aPageCutShortBeforeTheViewDoesNotReadTwoPagesWithoutEnd() async throws {
    let view = try PagedView()
    let base = try #require(view.engine.client.requestStub)
    var asked: [UInt32] = []
    view.engine.client.requestStub = { method, params in
      guard method == .fileRead else { return try await base(method, params) }
      let from = UInt32(params["fromLine"].int ?? 0)
      asked.append(from)
      let answer = try await base(method, params)
      guard from < 3_000 else { return answer }
      var page = try answer.decoded(FileReadResult.self)
      guard page.toLine > 3_000 else { return answer }
      page.lines = Array(page.lines.prefix(Int(3_000 - from)))
      page.toLine = 3_000
      return try .encoded(page)
    }

    func settleDraws() async throws {
      for _ in 0..<6 {
        try await until { view.pager.asking == nil }
        view.draw()
        await view.letRun()
      }
    }

    view.scroll(to: 3_400)
    try await settleDraws()
    #expect(asked == [2_900, 3_400])
    #expect(view.page == [3_400, 5_400])

    view.scroll(to: 3_399)
    try await settleDraws()
    #expect(asked == [2_900, 3_400, 3_399])
    #expect(view.page == [3_399, 5_399])
    #expect(view.engine.view?.cutAt == 3_000)

    // Forgotten on a new connection, on an edit, and on a new revision.
    let file = try #require(view.engine.view?.file)
    let pane = Pane(
      paneId: file.paneId, workspaceId: file.workspaceId, name: "a.txt", cwd: "/repo",
      mode: .editor, state: .idle, source: .protocol, confidence: 1, phrase: "", generation: 1,
      cols: 80, rows: 24, record: false)
    try view.engine.client.applyEditorSnapshot(["files": [try .encoded(file)]], panes: [pane])
    #expect(view.engine.view?.cutAt == nil)

    // After forgetting, the view at 3,399 asks for 2,899 once more, is cut at 3,000, and settles.
    try await settleDraws()
    #expect(asked == [2_900, 3_400, 3_399, 2_899, 3_399])
    #expect(view.engine.view?.cutAt == 3_000)

    let at = TextPosition(line: 3_400, column: 0)
    view.engine.client.enqueueEditorEdits(
      fileId: "file-1", edits: [TextEdit(range: TextRange(start: at, end: at), text: "x")])
    #expect(view.engine.view?.cutAt == nil)
    await view.engine.client.settleEditorWrites("file-1")

    view.engine.client.editorFiles["file-1"]?.cutAt = 3_000
    var next = file
    next.revision = "9"
    view.engine.client.upsertEditor(next)
    #expect(view.engine.view?.cutAt == nil)
    view.engine.client.invalidateEditorRefresh("file-1")
  }
#endif
