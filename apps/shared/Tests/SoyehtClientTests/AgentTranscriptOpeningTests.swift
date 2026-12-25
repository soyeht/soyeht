#if os(macOS)
  import AppKit
  import Testing

  @testable import SoyehtClient

  /// A layout and a scroll view with the marker in its content, without SwiftUI: what SwiftUI calls
  /// in no fixed order is called here in the order of a test.
  @MainActor private final class OpeningTranscript {
    private final class Document: NSView {
      override var isFlipped: Bool { true }
    }

    let layout = AgentTranscriptLayout()
    let rows = AgentTranscriptRows(ids: (0..<200).map(String.init), lines: { _ in 5 })
    let scroll = NSScrollView(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
    private let document = Document()
    private let marker = TranscriptScrollMarker.MarkerView()
    private let window: NSWindow
    /// The row's lower edge, and where the view is when that is at the viewport's.
    static let edge: CGFloat = 5000
    static let place: CGFloat = edge - 400

    init() {
      scroll.scrollerStyle = .overlay
      scroll.documentView = document
      window = NSWindow(
        contentRect: scroll.frame, styleMask: .borderless, backing: .buffered, defer: false)
      window.contentView = scroll
      marker.transcript = layout
      layout.scroller.marker = marker
      // As SwiftUI draws them first.
      _ = layout.rows(rows, from: .row("100"))
    }

    var offset: CGFloat { scroll.contentView.bounds.origin.y }

    /// The content is that high, and the marker is in it: AppKit lays both out.
    func layOut(height: CGFloat) {
      document.setFrameSize(NSSize(width: 400, height: height))
      if marker.superview == nil { document.addSubview(marker) }
      marker.setFrameSize(document.frame.size)
      window.contentView?.layoutSubtreeIfNeeded()
    }

    func report(room: CGFloat = 400, byPerson: Bool = false) {
      layout.report(
        AgentTranscriptGeometry(contentHeight: 20_000, containerHeight: room, offsetY: offset),
        of: rows, isPinned: false, byPerson: byPerson)
    }

    func measure() {
      layout.placed("100", at: CGRect(x: 0, y: Self.edge - 100, width: 1, height: 100))
    }

    func scroll(to y: CGFloat) { scroll.contentView.setBoundsOrigin(NSPoint(x: 0, y: y)) }
  }

  /// The first conversation after the app starts: SwiftUI says where the scroll view is, and the
  /// trip is ended, before the row is asked for. It opens at its row in that layout, and the trip is
  /// over then: a scroll stays, and so does the place when the viewport gets shorter.
  @MainActor @Test(arguments: [false, true])
  func aTranscriptReportedBeforeItIsOpenedStillOpensAtItsRow(scrollsAtOnce: Bool) async throws {
    let transcript = OpeningTranscript()
    transcript.layout.arrive(transcript.rows, isPinned: false)
    transcript.report()
    transcript.layout.open(transcript.rows, at: .row("100"))
    transcript.measure()
    #expect(transcript.offset == 0)
    transcript.layOut(height: 20_000)
    #expect(transcript.offset == OpeningTranscript.place)
    // The person's own scroll ends it before the next turn does.
    if scrollsAtOnce {
      transcript.scroll(to: 3000)
      transcript.report(byPerson: true)
    }
    try await Task.sleep(for: .milliseconds(20))
    if !scrollsAtOnce { transcript.scroll(to: 3000) }
    #expect(transcript.offset == 3000)
    transcript.report(room: 380)
    try await Task.sleep(for: .milliseconds(20))
    #expect(transcript.offset == 3000)
  }

  /// Until `arrive`, the row stays over a composer that takes its room later; a scroll of the person
  /// ends that too.
  @MainActor @Test(arguments: [false, true])
  func aTranscriptOnItsWayKeepsItsRowUntilThePersonScrolls(scrolls: Bool) {
    let transcript = OpeningTranscript()
    transcript.layout.open(transcript.rows, at: .row("100"))
    transcript.measure()
    transcript.layOut(height: 20_000)
    #expect(transcript.offset == OpeningTranscript.place)
    transcript.scroll(to: 3000)
    transcript.report(byPerson: scrolls)
    transcript.scroll.setFrameSize(NSSize(width: 400, height: 380))
    transcript.scroll.layoutSubtreeIfNeeded()
    transcript.report(room: 380)
    #expect(transcript.offset == (scrolls ? 3000 : OpeningTranscript.edge - 380))
  }

  /// The row is measured while the content is not as high yet: the view waits for the height, and
  /// goes there once and no further.
  @MainActor @Test func aTranscriptWhoseContentIsStillShortOpensOnceItHasItsHeight() async throws {
    let transcript = OpeningTranscript()
    transcript.layout.open(transcript.rows, at: .row("100"))
    transcript.layOut(height: 600)
    transcript.measure()
    #expect(transcript.offset == 0 && !transcript.layout.scroller.isOnItsWay)
    transcript.layOut(height: 20_000)
    #expect(transcript.offset == OpeningTranscript.place)
    try await Task.sleep(for: .milliseconds(20))
    #expect(transcript.offset == OpeningTranscript.place)
  }
#endif
