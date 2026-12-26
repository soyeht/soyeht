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
      let size: CGSize

      var body: some View {
        Group {
          if stage.shows {
            AgentConversationView(
              client: client, paneId: PaneInteriorFixture.paneId, showsConfiguration: false,
              style: .pane(SoyehtThemeColorSet(palette: TerminalColorTheme.neoMilk.palette)))
          } else {
            Color.clear
          }
        }.frame(width: size.width, height: size.height)
      }
    }

    private let size: CGSize
    /// The last line is above the padding of the content's end, inside this height of the bottom.
    private static let tail: CGFloat = 90

    let stage = Stage()
    let client: EngineClient
    private let host: NSView
    private let window: NSWindow

    init(_ messages: some Sequence<TranscriptMessage>, height: CGFloat = 440) {
      size = CGSize(width: 420, height: height)
      PaneInteriorRendering.registerFonts()
      client = PaneInteriorFixture.client(messages: Array(messages))
      client.agentPanes[PaneInteriorFixture.paneId]?.permission = nil
      host = NSHostingView(rootView: Root(stage: stage, client: client, size: size))
      host.frame = CGRect(origin: .zero, size: size)
      window = NSWindow(
        contentRect: host.frame, styleMask: .borderless, backing: .buffered, defer: false)
      window.contentView = host
    }

    /// The panes' workspace leaves the screen and comes back.
    static func comeBack(
      _ panes: [ReturningPane], whileAway: @MainActor () -> Void = {}
    ) async throws {
      for pane in panes { pane.stage.shows = false }
      // A view that is not gone yet still records where it is, over what is recorded meanwhile.
      try await waitUntil { panes.allSatisfy { $0.transcript == nil } }
      try await waitUntil { panes.allSatisfy { $0.scroll?.isRestoring == true } }
      whileAway()
      for pane in panes { pane.stage.shows = true }
    }

    /// How long a pane is left alone before it is looked at: drawing it here lays it out, which
    /// could mend what it shows.
    static let rest = Duration.milliseconds(1500)

    /// Lays the view out before anything it does later has had a turn: what a person sees first.
    func layOutItsFirstFrame() { host.layoutSubtreeIfNeeded() }

    /// The first frame of a transcript that comes back. SwiftUI does not always put the list in with
    /// the layout asked for here: it can wait for a turn of its own.
    func isBackInItsFirstFrame() async throws {
      layOutItsFirstFrame()
      guard transcript == nil else { return }
      try await waitUntil {
        layOutItsFirstFrame()
        return transcript != nil
      }
    }

    /// Whether the viewport is at the end of the content.
    var isAtItsEnd: Bool {
      guard let transcript, let document = transcript.documentView else { return false }
      return abs(document.frame.height - transcript.contentView.bounds.maxY) <= 1
    }

    /// Waits until the last line is drawn above the composer, and stays there.
    func showsItsLastLine() async throws -> Bool {
      let deadline = ContinuousClock.now + TestDeadline.loadScaled(TestDeadline.quiet)
      var (steady, looks) = (0, 0)
      // On a busy main actor the time can be over after a few looks, which prove nothing.
      repeat {
        try await Task.sleep(for: .milliseconds(100))
        steady = isAtItsEnd && drawsItsEnd ? steady + 1 : 0
        looks += 1
      } while steady < 3 && (looks < 20 || ContinuousClock.now < deadline)
      return steady >= 3
    }

    var transcript: NSScrollView? { transcriptScrollView(in: host) }
    var scroll: AgentTranscriptScroll? { client.agentPanes[PaneInteriorFixture.paneId]?.scroll }

    /// Whether anything but the background is drawn in the last lines of the transcript.
    var drawsItsEnd: Bool { inkPerLine(last: Int(Self.tail)).reduce(0, +) > 40 }

    /// How far above the bottom of the viewport the lowest line drawn is. The end of the content
    /// draws nothing, and is a fixed distance under the last row: this distance says where it is.
    var emptyLinesAtTheEnd: Int? {
      let ink = inkPerLine()
      return ink.lastIndex { $0 > 0 }.map { ink.count - 1 - $0 }
    }

    /// For each line of the transcript's viewport, or its last ones, the pixels that are not the
    /// background. Plain loops: this runs on the main actor, which every other test waits for.
    private func inkPerLine(last: Int = .max) -> [Int] {
      guard let height = transcript?.frame.height,
        let bitmap = NSBitmapImageRep(
          bitmapDataPlanes: nil, pixelsWide: Int(size.width),
          pixelsHigh: Int(size.height), bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true,
          isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)
      else { return [] }
      host.cacheDisplay(in: host.bounds, to: bitmap)
      guard let data = bitmap.bitmapData else { return [] }
      let (bytes, stride) = (bitmap.bitsPerPixel / 8, bitmap.bytesPerRow)
      // Without the last two lines, where the composer's edge may be.
      let lines = Int(height) - 2
      return (max(0, lines - last)..<lines).map { y in
        let ground = y * stride + 2 * bytes
        let (red, green, blue) = (Int(data[ground]), Int(data[ground + 1]), Int(data[ground + 2]))
        var (ink, at) = (0, ground)
        // Without the edge, where a scroller may be.
        let end = y * stride + (bitmap.pixelsWide - 16) * bytes
        while at < end {
          if abs(Int(data[at]) - red) > 30 || abs(Int(data[at + 1]) - green) > 30
            || abs(Int(data[at + 2]) - blue) > 30
          {
            ink += 1
          }
          at += bytes
        }
        return ink
      }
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

  /// One after the other: each draws whole panes on the main actor, and all
  /// of them at once would keep it from the other tests, whose waits run out.
  @Suite(.serialized) struct AgentTranscriptReturnTests {
    /// A workspace of such panes, left and come back to. With lazy rows only, some of them came to
    /// rest blank on macOS 26.4, at the end of a height guessed from the tall row and past the last.
    @MainActor @Test func panesOfOneTallMessageAndShortRowsComeBackWithTheirLastLineInView()
      async throws
    {
      let shapes = [(40, 4), (90, 2), (160, 2)]
      let panes = shapes.map { ReturningPane(tallThenShort(lines: $0.0, steps: $0.1)) }
      defer { for pane in panes { pane.close() } }
      for visit in 0...1 {
        if visit > 0 { try await ReturningPane.comeBack(panes) }
        try await Task.sleep(for: ReturningPane.rest)
        for (pane, shape) in zip(panes, shapes) {
          try #require(await pane.showsItsLastLine(), "\(shape) is blank on visit \(visit)")
        }
      }
    }

    /// A pane too low for the reply before the last message: whole, that message is in view.
    @MainActor @Test(arguments: [223, 264])
    func aVeryLowPaneOpensWithItsLastLineInView(height: CGFloat) async throws {
      let pane = ReturningPane(
        [
          PaneInteriorFixture.message(
            "1", role: .assistant, text: (1...20).map { "Line \($0)." }.joined(separator: "\n\n")),
          PaneInteriorFixture.message("2", role: .user, text: "reply with three short sentences"),
        ], height: height)
      defer { pane.close() }
      #expect(try await pane.showsItsLastLine())
    }

    /// It opens there: the start of the conversation is not shown first.
    @MainActor @Test func aTranscriptThatComesBackIsAtItsEndInItsFirstLayout() async throws {
      let pane = ReturningPane(tallThenShort(lines: 40, steps: 4))
      defer { pane.close() }
      try #require(await pane.showsItsLastLine())
      for visit in 1...2 {
        try await ReturningPane.comeBack([pane])
        try await pane.isBackInItsFirstFrame()
        #expect(pane.isAtItsEnd, "not at the end on visit \(visit)")
      }
    }

    /// With more rows than are laid out, so with the space of the older ones above, which is
    /// estimated. Its end is where its rows end, to a point: the last line is as far from the bottom
    /// as in a pane of the last rows only, which are all laid out.
    @MainActor @Test func aTranscriptWithOlderRowsComesBackAtItsEnd() async throws {
      let messages = tallThenShort(lines: 90, steps: 30)
      let pane = ReturningPane(messages)
      let exact = ReturningPane(messages.suffix(20))
      defer { for pane in [pane, exact] { pane.close() } }
      try #require(await pane.showsItsLastLine())
      try #require(await exact.showsItsLastLine())
      let distance = try #require(exact.emptyLinesAtTheEnd)
      try await ReturningPane.comeBack([pane])
      try await pane.isBackInItsFirstFrame()
      #expect(pane.isAtItsEnd)
      try await Task.sleep(for: ReturningPane.rest)
      try #require(await pane.showsItsLastLine())
      let away = try #require(pane.emptyLinesAtTheEnd)
      #expect(abs(away - distance) <= 1, "\(away) and not \(distance) points")
    }

    /// Left higher up, it is there in its first layout: the lower edge of that row is at the
    /// viewport's, over a composer that has taken its room only then.
    @MainActor @Test func aTranscriptLeftHigherUpIsAtItsRowInItsFirstLayout() async throws {
      let messages = tallThenShort(lines: 30, steps: 40)
      // Among the rows a pane that is not shown still holds.
      let left = messages[messages.count - 30].localId
      let pane = ReturningPane(messages)
      defer { pane.close() }
      try #require(await pane.showsItsLastLine())
      try await ReturningPane.comeBack([pane]) {
        pane.scroll?.record(bottomVisibleId: left)
      }
      try await pane.isBackInItsFirstFrame()
      let first = try #require(pane.transcript?.contentView.bounds.origin.y)
      #expect(first > 0 && !pane.isAtItsEnd)
      try await Task.sleep(for: ReturningPane.rest)
      let settled = try #require(pane.transcript?.contentView.bounds.origin.y)
      #expect(abs(first - settled) <= 1, "opened at \(first), and moved to \(settled)")
    }

    /// The pane leaves in the turn its restoration would end in: what it reports from then on, and
    /// the next view before its own restoration, is still not the person's.
    @MainActor @Test func aPaneThatLeavesAsItsRestorationEndsStaysRestoring() async throws {
      let pause = AgentTranscriptScroll.restorePassMs
      var met = false
      // On a busy machine the last pause can end before the main actor is held: another pane then.
      for _ in 1...5 where !met {
        let pane = ReturningPane(tallThenShort(lines: 40, steps: 4))
        defer { pane.close() }
        pane.layOutItsFirstFrame()
        let scroll = try #require(pane.scroll)
        // Each pause ends while the main actor is held, and the next starts once it is let go.
        for _ in 1...AgentTranscriptScroll.restorePasses {
          try await Task.sleep(for: .milliseconds(pause / 4))
          usleep(UInt32(pause * 1500))
        }
        met = scroll.isRestoring
        pane.stage.shows = false
        pane.layOutItsFirstFrame()
        try await waitUntil { pane.transcript == nil }
        try await Task.sleep(for: .milliseconds(pause))
        #expect(scroll.isRestoring)
      }
      #expect(met)
    }

    /// The row the person was at was let go of while the pane was away: the view opens at the end,
    /// where its restoration goes, and not at the start.
    @MainActor @Test func aTranscriptLeftAtARowThatIsGoneOpensAtItsEnd() async throws {
      let pane = ReturningPane(tallThenShort(lines: 40, steps: 4))
      defer { pane.close() }
      try #require(await pane.showsItsLastLine())
      try await ReturningPane.comeBack([pane]) {
        pane.scroll?.record(bottomVisibleId: "gone")
      }
      try await pane.isBackInItsFirstFrame()
      #expect(pane.isAtItsEnd)
    }

    /// Read from its start to its end, over rows whose heights were only estimated until then, it
    /// has rows in view at every stop.
    @MainActor @Test func aReturnedTranscriptIsDrawnWhereverItIsRead() async throws {
      let pane = ReturningPane(tallThenShort(lines: 110, steps: 12))
      defer { pane.close() }
      try await ReturningPane.comeBack([pane])
      try #require(await pane.showsItsLastLine())
      // Until the restoration is over it takes the view to its end again.
      let scroll = try #require(pane.scroll)
      let restored = ContinuousClock.now + TestDeadline.loadScaled(TestDeadline.quiet)
      while scroll.isRestoring && ContinuousClock.now < restored {
        try await Task.sleep(for: .milliseconds(10))
      }
      try #require(!scroll.isRestoring)
      let scrollView = try #require(pane.transcript)
      let clip = scrollView.contentView
      let height = { scrollView.documentView?.frame.height ?? 0 }
      try #require(height() > clip.bounds.height * 2)
      NotificationCenter.default.post(
        name: NSScrollView.willStartLiveScrollNotification, object: scrollView)
      for part in 0...10 {
        let y = (height() - clip.bounds.height) * CGFloat(part) / 10
        clip.scroll(to: NSPoint(x: 0, y: y))
        scrollView.reflectScrolledClipView(clip)
        NotificationCenter.default.post(
          name: NSScrollView.didLiveScrollNotification, object: scrollView)
        let deadline = ContinuousClock.now + TestDeadline.loadScaled(TestDeadline.quiet)
        repeat {
          try await Task.sleep(for: .milliseconds(10))
        } while !pane.drawsItsEnd && ContinuousClock.now < deadline
        #expect(pane.drawsItsEnd, "nothing is drawn \(part) tenths down")
        #expect(abs(clip.bounds.minY - y) < clip.bounds.height, "moved from \(part) tenths down")
      }
      NotificationCenter.default.post(
        name: NSScrollView.didEndLiveScrollNotification, object: scrollView)
    }
  }
#endif
