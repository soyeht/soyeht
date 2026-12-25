#if os(macOS)
  import AppKit
  import SwiftUI
  import Testing

  @testable import SoyehtClient

  /// The conversation's scroll views use thin overlay scrollers that hide at rest (HIG, Scroll
  /// views), also on a Mac whose mouse makes AppKit fall back to the legacy scroller, and again
  /// after the system scroller preference changes.
  @MainActor @Test func agentConversationScrollViewsUseOverlayScrollers() throws {
    let (host, window, scrollViews) = settledOverlayHost()
    defer { withExtendedLifetime(window) {} }
    for scrollView in scrollViews {
      #expect(scrollView.scrollerStyle == .overlay)
      #expect(scrollView.autohidesScrollers)
    }

    // What AppKit does when a mouse is attached: the legacy scroller with a track.
    for scrollView in scrollViews {
      scrollView.scrollerStyle = .legacy
      scrollView.autohidesScrollers = false
    }
    NotificationCenter.default.post(
      name: NSScroller.preferredScrollerStyleDidChangeNotification, object: nil)
    settle(host) { overlaid(descendants(of: host)) }
    for scrollView in descendants(of: host) {
      #expect(scrollView.scrollerStyle == .overlay)
      #expect(scrollView.autohidesScrollers)
    }
  }

  /// AppKit and SwiftUI may put the preferred style back on a scroll view at any time, not only
  /// when the system preference changes: the pane's scroll views go back to the overlay style.
  @MainActor @Test func aScrollViewPutBackToTheLegacyStyleBecomesOverlayAgain() throws {
    let (host, window, scrollViews) = settledOverlayHost()
    defer { withExtendedLifetime(window) {} }
    for scrollView in scrollViews { scrollView.scrollerStyle = .legacy }
    settle(host) { overlaid(descendants(of: host)) }
    for scrollView in descendants(of: host) { #expect(scrollView.scrollerStyle == .overlay) }
  }

  /// A compact list that names the axis it hides has no scroller on it, also with the legacy
  /// style and the always-visible setting (a mouse attached), and still scrolls.
  @MainActor @Test func aListThatHidesItsVerticalScrollerHasNoneAndStillScrolls() throws {
    let host = NSHostingView(
      rootView: ScrollView(.vertical) {
        VStack(spacing: 0) {
          ForEach(0..<20, id: \.self) { Text("\($0)").frame(width: 40, height: 40) }
        }
      }
      .scrollIndicators(.visible)
      .overlayScrollersWithin(hiding: .vertical)
      .frame(width: 80, height: 200))
    host.frame = CGRect(x: 0, y: 0, width: 80, height: 200)
    let window = NSWindow(
      contentRect: host.frame, styleMask: .borderless, backing: .buffered, defer: false)
    defer { withExtendedLifetime(window) {} }
    window.contentView = host
    settle(host) { descendants(of: host).allSatisfy { !$0.hasVerticalScroller } }
    let scrollViews = descendants(of: host)
    #expect(!scrollViews.isEmpty)
    for scrollView in scrollViews {
      #expect(!scrollView.hasVerticalScroller)
      #expect(scrollView.scrollerStyle == .overlay)
      let content = try #require(scrollView.documentView)
      #expect(content.frame.height > scrollView.contentSize.height)
    }
    // What a mouse and the "Always" setting do: the legacy scroller comes back; it goes again.
    for scrollView in scrollViews {
      scrollView.scrollerStyle = .legacy
      scrollView.hasVerticalScroller = true
    }
    settle(host) { descendants(of: host).allSatisfy { !$0.hasVerticalScroller } }
    for scrollView in descendants(of: host) {
      #expect(!scrollView.hasVerticalScroller)
      #expect(scrollView.scrollerStyle == .overlay)
    }
  }

  /// How a view gives its scroll view the overlay style: from around it, or from its content.
  enum OverlayMarker: CaseIterable { case around, inside }

  /// The legacy scroller takes 17 points from the content, and SwiftUI did not give them back once
  /// the style was the overlay one a turn later. So the style is given back in the call that takes
  /// it, the content stays as wide as the scroll view, and the reader's place stays.
  @MainActor @Test(arguments: OverlayMarker.allCases)
  func theContentKeepsItsWidthWhenTheLegacyStyleComes(marker: OverlayMarker) throws {
    let rows = VStack(spacing: 0) {
      ForEach(0..<40, id: \.self) { Text("\($0)").frame(maxWidth: .infinity, minHeight: 30) }
    }
    let view =
      switch marker {
      case .around: AnyView(ScrollView { rows }.overlayScrollersWithin())
      case .inside: AnyView(ScrollView { rows.forceEnclosingOverlayScrollers() })
      }
    let (host, window) = offscreenHost(view, resizes: true)
    defer { withExtendedLifetime(window) {} }
    host.layoutSubtreeIfNeeded()
    let scrollView = try #require(descendants(of: host).first)
    // In the pass that built it, whatever style this machine prefers.
    #expect(scrollView.scrollerStyle == .overlay)
    scrollView.contentView.scroll(to: NSPoint(x: 0, y: 100))
    try takeLegacyStyle(scrollView, in: host)
    #expect(scrollView.contentView.bounds.minY == 100)
  }

  /// The same for the conversation: its transcript, which stays at its end, and the card of a
  /// request, whose scroll view comes after the pane was shown.
  @MainActor @Test func theConversationKeepsItsWidthWhenTheLegacyStyleComes() throws {
    let client = PaneInteriorFixture.client(messages: [
      PaneInteriorFixture.message(
        "1", role: .assistant, text: (1...40).map { "Line \($0)." }.joined(separator: "\n\n"))
    ])
    let request = try #require(client.agentPanes[PaneInteriorFixture.paneId]?.permission)
    client.agentPanes[PaneInteriorFixture.paneId]?.permission = nil
    let (host, window) = offscreenHost(conversation(client), resizes: true)
    defer { withExtendedLifetime(window) {} }
    host.layoutSubtreeIfNeeded()
    let before = descendants(of: host)
    for scrollView in before {
      #expect(scrollView.documentView?.frame.width == scrollView.frame.width)
    }
    settle(host) { overlaid(before) }
    client.agentPanes[PaneInteriorFixture.paneId]?.permission = request
    settle(host) { descendants(of: host).count > before.count }
    let card = try #require(descendants(of: host).first { !before.contains($0) })
    #expect(card.scrollerStyle == .overlay)
    let transcript = try #require(
      before.max { ($0.documentView?.frame.height ?? 0) < ($1.documentView?.frame.height ?? 0) })
    for scrollView in [card, transcript] { try takeLegacyStyle(scrollView, in: host) }
    settle(host) { overlaid(descendants(of: host)) }
    let height = try #require(transcript.documentView).frame.height
    #expect(height > transcript.contentView.bounds.height)
    #expect(abs(transcript.contentView.bounds.maxY - height) <= 1)
  }

  /// Every look comes here: a scroll view that has the style already is not laid out for it.
  @MainActor @Test func theOverlayStyleIsGivenOnce() {
    final class Counting: NSScrollView {
      var tiles = 0
      override func tile() {
        tiles += 1
        super.tile()
      }
    }
    let scrollView = Counting(frame: CGRect(x: 0, y: 0, width: 100, height: 100))
    scrollView.documentView = NSView(frame: CGRect(x: 0, y: 0, width: 100, height: 300))
    scrollView.hasVerticalScroller = true
    scrollView.scrollerStyle = .legacy
    let keeper = OverlayScrollerKeeper()
    keeper.keep(scrollView)
    #expect(scrollView.scrollerStyle == .overlay)
    scrollView.layoutSubtreeIfNeeded()
    scrollView.tiles = 0
    for _ in 0..<10 { keeper.keep(scrollView) }
    #expect(scrollView.tiles == 0 && !scrollView.needsLayout)
  }

  /// Puts the legacy style on the scroll view, as SwiftUI does when it updates one on a Mac with a
  /// mouse, and has the view laid out anew before the main loop turns.
  @MainActor private func takeLegacyStyle(_ scrollView: NSScrollView, in host: NSView) throws {
    scrollView.scrollerStyle = .legacy
    host.setFrameSize(NSSize(width: host.frame.width - 20, height: host.frame.height))
    host.layoutSubtreeIfNeeded()
    #expect(scrollView.scrollerStyle == .overlay)
    #expect(try #require(scrollView.documentView).frame.width == scrollView.frame.width)
  }

  @MainActor private func conversation(_ client: EngineClient) -> some View {
    AgentConversationView(
      client: client, paneId: PaneInteriorFixture.paneId, showsConfiguration: false,
      style: .pane(SoyehtThemeColorSet(palette: TerminalColorTheme.neoMilk.palette)))
  }

  /// The conversation in a window, once its scroll views have the overlay style: the host, the
  /// window that must stay alive with it, and the scroll views.
  @MainActor private func settledOverlayHost() -> (
    NSView, NSWindow, [NSScrollView]
  ) {
    let (host, window) = offscreenHost(conversation(PaneInteriorFixture.client()))
    settle(host) { overlaid(descendants(of: host)) }
    let scrollViews = descendants(of: host)
    #expect(!scrollViews.isEmpty)
    return (host, window, scrollViews)
  }

  /// Lays the view out and runs the main loop until `done` holds: at least 20 turns and up to 30
  /// seconds. While this test turns the loop, the main queue also runs other tests' main-actor
  /// work, so on a busy machine a turn can take seconds and a short wall-clock limit ends after
  /// a few turns. The expectations that follow say what is still wrong after the wait.
  @MainActor private func settle(_ host: NSView, until done: () -> Bool) {
    let deadline = Date().addingTimeInterval(30)
    var turns = 0
    repeat {
      host.layoutSubtreeIfNeeded()
      RunLoop.current.run(until: Date().addingTimeInterval(0.05))
      turns += 1
    } while !done() && (turns < 20 || Date() < deadline)
  }

  @MainActor private func overlaid(_ scrollViews: [NSScrollView]) -> Bool {
    !scrollViews.isEmpty
      && scrollViews.allSatisfy { $0.scrollerStyle == .overlay && $0.autohidesScrollers }
  }

  @MainActor private func descendants(of view: NSView) -> [NSScrollView] {
    view.subviews.flatMap { child in
      ((child as? NSScrollView).map { [$0] } ?? []) + descendants(of: child)
    }
  }
#endif
