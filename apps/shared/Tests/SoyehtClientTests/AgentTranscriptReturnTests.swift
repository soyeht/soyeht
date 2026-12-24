#if os(macOS)
  import AppKit
  import SoyehtProtocol
  import SwiftUI
  import Testing

  @testable import SoyehtClient

  /// An agent pane whose workspace leaves the screen and comes back: its view is taken down and
  /// made again, in a window that is never put on screen. What is asserted is what is drawn.
  @MainActor private final class ReturningPane {
    @MainActor @Observable final class Stage { var shows = true }

    private struct Root: View {
      let stage: Stage
      let client: EngineClient

      var body: some View {
        Group {
          if stage.shows {
            AgentConversationView(
              client: client, paneId: PaneInteriorFixture.paneId, showsConfiguration: false,
              style: .pane(SoyehtThemeColorSet(palette: TerminalColorTheme.neoMilk.palette)))
          } else {
            Color.clear
          }
        }.frame(width: ReturningPane.size.width, height: ReturningPane.size.height)
      }
    }

    static let size = CGSize(width: 420, height: 440)
    /// The last line is above the padding of the content's end, inside this height of the bottom.
    private static let tail: CGFloat = 90

    let stage = Stage()
    let client: EngineClient
    private let host: NSView
    private let window: NSWindow

    init(_ messages: [TranscriptMessage]) {
      PaneInteriorRendering.registerFonts()
      client = PaneInteriorFixture.client(messages: messages)
      client.agentPanes[PaneInteriorFixture.paneId]?.permission = nil
      host = NSHostingView(rootView: Root(stage: stage, client: client))
      host.frame = CGRect(origin: .zero, size: Self.size)
      window = NSWindow(
        contentRect: host.frame, styleMask: .borderless, backing: .buffered, defer: false)
      window.contentView = host
    }

    /// The panes' workspace leaves the screen and comes back.
    static func comeBack(_ panes: [ReturningPane]) async throws {
      for pane in panes { pane.stage.shows = false }
      try await Task.sleep(for: .milliseconds(150))
      for pane in panes { pane.stage.shows = true }
    }

    /// How long a pane is left alone before it is looked at: drawing it here lays it out, which
    /// could mend what it shows.
    static let rest = Duration.milliseconds(1500)

    /// Lays the view out before anything it does later has had a turn: what a person sees first.
    func layOutItsFirstFrame() { host.layoutSubtreeIfNeeded() }

    /// Whether the viewport is at the end of the content.
    var isAtItsEnd: Bool {
      guard let transcript, let document = transcript.documentView else { return false }
      return abs(document.frame.height - transcript.contentView.bounds.maxY) <= 1
    }

    /// Waits until the last line is drawn above the composer, and stays there.
    func showsItsLastLine() async throws -> Bool {
      let deadline = ContinuousClock.now + TestDeadline.loadScaled(TestDeadline.quiet)
      var steady = 0
      repeat {
        try await Task.sleep(for: .milliseconds(100))
        steady = isAtItsEnd && drawsItsEnd ? steady + 1 : 0
      } while steady < 3 && ContinuousClock.now < deadline
      return steady >= 3
    }

    var transcript: NSScrollView? {
      var found: [NSScrollView] = []
      func walk(_ view: NSView) {
        if let scrollView = view as? NSScrollView { found.append(scrollView) }
        view.subviews.forEach(walk)
      }
      walk(host)
      return found.max {
        ($0.documentView?.frame.height ?? 0) < ($1.documentView?.frame.height ?? 0)
      }
    }

    /// Whether anything but the background is drawn in the last lines of the transcript.
    var drawsItsEnd: Bool {
      guard let height = transcript?.frame.height,
        let bitmap = NSBitmapImageRep(
          bitmapDataPlanes: nil, pixelsWide: Int(Self.size.width),
          pixelsHigh: Int(Self.size.height), bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true,
          isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)
      else { return false }
      host.cacheDisplay(in: host.bounds, to: bitmap)
      guard let data = bitmap.bitmapData else { return false }
      let bytes = bitmap.bitsPerPixel / 8
      var ink = 0
      for y in Int(height - Self.tail)..<Int(height) - 2 {
        let row = data + y * bitmap.bytesPerRow
        // Without the edge, where a scroller may be.
        for x in 2..<bitmap.pixelsWide - 16 {
          let pixel = row + x * bytes
          let ground = row + 2 * bytes
          if (0..<3).contains(where: { abs(Int(pixel[$0]) - Int(ground[$0])) > 30 }) { ink += 1 }
        }
      }
      return ink > 40
    }

    func close() { window.contentView = NSView() }
  }

  /// A person's very tall message (a picked page element), then the short rows of an agent that
  /// works. A lazy stack that has measured the first row guesses the others as tall.
  @MainActor private func tallThenShort(lines: Int, steps: Int) -> [TranscriptMessage] {
    var rows = [
      PaneInteriorFixture.message(
        "0001", role: .user,
        text: (1...lines).map { "selector \($0): div.card > h1" }.joined(separator: "\n"))
    ]
    func id() -> String { String(format: "%04d", rows.count + 1) }
    for step in 1...steps {
      rows.append(
        TranscriptMessage(
          localId: id(), generation: 1, seq: id(), role: .assistant, kind: .thought,
          text: "Looking for the title of the page.", complete: true))
      rows.append(
        PaneInteriorFixture.tool(id(), kind: "search", title: "tinycache", status: .completed))
      if step.isMultiple(of: 2) {
        rows.append(
          PaneInteriorFixture.tool(id(), kind: "edit", title: "index.html", status: .completed))
      }
    }
    rows.append(
      PaneInteriorFixture.message(
        id(), role: .assistant, text: "Changed the title in index.html."))
    return rows
  }

  /// A workspace of such panes, left and come back to. With lazy rows only, some of them came to
  /// rest blank on macOS 26.4, at the end of a height guessed from the tall row and past the last.
  @MainActor @Test func panesOfOneTallMessageAndShortRowsComeBackWithTheirLastLineInView()
    async throws
  {
    let shapes = [(40, 4), (70, 4), (90, 2), (110, 2), (130, 2), (140, 2), (160, 2)]
    let panes = shapes.map { ReturningPane(tallThenShort(lines: $0.0, steps: $0.1)) }
    defer { for pane in panes { pane.close() } }
    for visit in 0...3 {
      if visit > 0 { try await ReturningPane.comeBack(panes) }
      try await Task.sleep(for: ReturningPane.rest)
      for (pane, shape) in zip(panes, shapes) {
        try #require(await pane.showsItsLastLine(), "\(shape) is blank on visit \(visit)")
      }
    }
  }

  /// It opens there: the start of the conversation is not shown first.
  @MainActor @Test func aTranscriptThatComesBackIsAtItsEndInItsFirstLayout() async throws {
    let pane = ReturningPane(tallThenShort(lines: 40, steps: 4))
    defer { pane.close() }
    try #require(await pane.showsItsLastLine())
    for visit in 1...3 {
      try await ReturningPane.comeBack([pane])
      pane.layOutItsFirstFrame()
      #expect(pane.isAtItsEnd, "not at the end on visit \(visit)")
    }
  }

  /// The end of the scroll view's content is the end of the rows: reading the conversation from
  /// its start does not change the height, as it does when heights were guessed.
  @MainActor @Test func theHeightOfAReturnedTranscriptIsNotAGuess() async throws {
    let pane = ReturningPane(tallThenShort(lines: 110, steps: 12))
    defer { pane.close() }
    try await ReturningPane.comeBack([pane])
    try #require(await pane.showsItsLastLine())
    let scrollView = try #require(pane.transcript)
    let document = try #require(scrollView.documentView)
    let height = document.frame.height
    let room = scrollView.contentView.bounds.height
    try #require(height > room * 2)
    var off: CGFloat = 0
    for offset in stride(from: 0, through: height - room, by: room / 2) {
      scrollView.contentView.scroll(to: NSPoint(x: 0, y: offset))
      scrollView.reflectScrolledClipView(scrollView.contentView)
      scrollView.layoutSubtreeIfNeeded()
      try await Task.sleep(for: .milliseconds(20))
      off = max(off, abs(document.frame.height - height))
    }
    #expect(off <= 1, "the height was \(off) points off")
  }

  /// A long conversation does not pay for the rows above the newest ones.
  @MainActor @Test func onlyTheNewestRowsAreLaidOutBeforeTheyAreInView() async throws {
    @MainActor final class Made { var rows: Set<Int> = [] }
    let made = Made()
    let newest = AgentTranscriptTail.newestRows
    let count = newest * 6
    func row(_ index: Int) -> some View {
      Color.clear.frame(height: 30).onAppear { made.rows.insert(index) }
    }
    let host = NSHostingView(
      rootView: ScrollView {
        AgentTranscriptStack(hasOlder: true) {
          ForEach(0..<count - newest, id: \.self) { row($0) }
        } newest: {
          ForEach(count - newest..<count, id: \.self) { row($0) }
        }
      }.frame(width: 300, height: 300))
    host.frame = CGRect(x: 0, y: 0, width: 300, height: 300)
    let window = NSWindow(
      contentRect: host.frame, styleMask: .borderless, backing: .buffered, defer: false)
    window.contentView = host
    defer { window.contentView = NSView() }
    await settle { made.rows.isSuperset(of: count - newest..<count) }
    #expect(made.rows.isSuperset(of: count - newest..<count))
    #expect(made.rows.count < newest * 2, "\(made.rows.count) of \(count) rows were laid out")
  }
#endif
