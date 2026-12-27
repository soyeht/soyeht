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
    let hidden: () -> Bool = {
      let views = descendants(of: host)
      return !views.isEmpty
        && views.allSatisfy { !$0.hasVerticalScroller && $0.scrollerStyle == .overlay }
    }
    settle(host) {
      hidden()
        && descendants(of: host).allSatisfy {
          ($0.documentView?.frame.height ?? 0) > $0.contentSize.height
        }
    }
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
    settle(host, until: hidden)
    for scrollView in descendants(of: host) {
      #expect(!scrollView.hasVerticalScroller)
      #expect(scrollView.scrollerStyle == .overlay)
    }
  }

  /// The conversation in a window, once its scroll views have the overlay style: the host, the
  /// window that must stay alive with it, and the scroll views.
  @MainActor private func settledOverlayHost() -> (
    NSView, NSWindow, [NSScrollView]
  ) {
    let (host, window) = offscreenHost(conversation())
    settle(host) { overlaid(descendants(of: host)) }
    let scrollViews = descendants(of: host)
    #expect(!scrollViews.isEmpty)
    return (host, window, scrollViews)
  }

  /// On a Mac with a mouse each conversation after the first was 17 points narrower than its pane
  /// (its scroll view was made with the legacy scroller). In a process of its own, because AppKit
  /// takes the preference up once, as the app starts.
  @Test func aConversationHasItsWholeWidthWhereTheSystemPrefersTheLegacyScroller() async {
    await #expect(processExitsWith: .success) {
      try await MainActor.run {
        // The legacy style, over what this Mac is set to, until the app says what it prefers.
        UserDefaults.standard.setVolatileDomain(
          ["AppleShowScrollBars": "Always"], forName: UserDefaults.argumentDomain)
        OverlayScrollers.preferInThisProcess()
        for _ in 1...2 { try expectWholeWidth() }
      }
    }
  }

  /// In its first layout, before anything done later has had a turn, and after one.
  @MainActor private func expectWholeWidth() throws {
    let (host, window) = offscreenHost(conversation())
    defer { withExtendedLifetime(window) {} }
    for _ in 1...2 {
      host.layoutSubtreeIfNeeded()
      let transcript = try #require(transcriptScrollView(in: host))
      #expect(transcript.documentView?.frame.width == transcript.frame.width)
      for scrollView in descendants(of: host) {
        #expect(scrollView.scrollerStyle == .overlay)
        #expect(scrollView.contentView.bounds.width == scrollView.frame.width)
      }
      RunLoop.current.run(until: Date().addingTimeInterval(0.1))
    }
  }

  @MainActor private func conversation() -> some View {
    AgentConversationView(
      client: PaneInteriorFixture.client(), paneId: PaneInteriorFixture.paneId,
      showsConfiguration: false,
      style: .pane(SoyehtThemeColorSet(palette: TerminalColorTheme.neoMilk.palette)))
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
