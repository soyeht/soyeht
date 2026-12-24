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
#endif
