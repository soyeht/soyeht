import CoreGraphics
import Testing

@testable import SoyehtClient

private func rows(_ count: Int, lines: Int = 5) -> AgentTranscriptRows {
  AgentTranscriptRows(ids: (0..<count).map(String.init), lines: { _ in lines })
}

/// A ruler whose rows of `laid` were measured, one under the other from `top`.
private func measured(
  _ heights: [Int: CGFloat], laid: Range<Int>, top: CGFloat = 0, room: CGFloat = 400
) -> AgentTranscriptRuler {
  var ruler = AgentTranscriptRuler()
  ruler.room = room
  var y = top
  for index in laid {
    let height = heights[index] ?? 100
    _ = ruler.place(String(index), at: CGRect(x: 0, y: y, width: 1, height: height))
    y += height + PaneInteriorMetrics.stackSpacing
  }
  return ruler
}

/// What is laid out follows the viewport: not the length of the conversation, nor how far up it is.
@Test func aTranscriptLaysOutAsManyRowsInALongConversationAsInAShortOne() {
  var ruler = AgentTranscriptRuler()
  ruler.room = 400
  let expected = ruler.ending(at: 150, of: rows(300)).count
  #expect(expected < 20)
  for count in [300, 1000, 5000] {
    for last in [count / 10, count / 2, count - 60] {
      let laid = ruler.ending(at: last, of: rows(count))
      #expect(laid.count == expected)
    }
    let newest = ruler.ending(at: count - 1, of: rows(count))
    #expect(newest.upperBound == count)
  }
}

/// The part of a row beyond the edge is margin, and the row above it stays as long as it is in
/// view.
@Test func aRowTallerThanTwoScreensDoesNotTakeTheRowInViewAboveItAway() throws {
  let rows = rows(10)
  // Row 8 ends 50 points under the top edge; row 9, the newest, is six screens tall.
  var ruler = measured([9: 2400], laid: 3..<10)
  let offset = try #require(ruler.frames["8"]).maxY - 50
  let next = ruler.next(rows, laid: 3..<10, offset: offset, isPinned: false) ?? 3..<10
  #expect(next.contains(8))
  #expect(next.upperBound == 10)
}

@Test func aTranscriptAddsRowsBeforeTheMarginIsUsedUpAndLetsGoOfThemOneSideAtATime() throws {
  let rows = rows(100)
  var ruler = measured([:], laid: 40..<60, top: 5000)
  let middle = try #require(ruler.frames["50"]).minY
  // Twenty rows of 112 points: a viewport of 400 with more than two on each side.
  let fewer = ruler.next(rows, laid: 40..<60, offset: middle, isPinned: false)
  let dropped = try #require(fewer)
  #expect(dropped.lowerBound > 40 && dropped.upperBound == 60)
  let near = try #require(ruler.frames["41"]).minY
  let more = ruler.next(rows, laid: 40..<60, offset: near, isPinned: false)
  let added = try #require(more)
  #expect(added.lowerBound < 40 && added.upperBound == 60)
  // A scroll that leaves half of the margin changes nothing.
  var still = measured([:], laid: 46..<58, top: 5000)
  let inside = try #require(still.frames["50"]).minY
  let same = still.next(rows, laid: 46..<58, offset: inside, isPinned: false)
  #expect(same == nil)
}

/// One that follows its end keeps the end laid out, whatever is above it, and lets go of the rest.
@Test func aTranscriptAtItsEndLaysOutItsNewestRowsAndLetsGoOfTheOthers() throws {
  let rows = rows(100)
  var ruler = measured([:], laid: 60..<100, top: 5000)
  let end = try #require(ruler.frames["99"]).maxY - 400
  let fewer = ruler.next(rows, laid: 60..<100, offset: end, isPinned: true)
  let laid = try #require(fewer)
  #expect(laid.lowerBound > 80 && laid.upperBound == 100)
  let same = ruler.next(rows, laid: laid, offset: end, isPinned: true)
  #expect(same == nil)
  // Taken there from far up: the end, and not the rows where the view still is.
  let far = ruler.next(rows, laid: 10..<20, offset: 1000, isPinned: true)
  #expect(far == laid)
}

/// An agent that works for days: what is known of its rows is let go of with them.
@Test func aRulerKnowsOfNoMoreRowsThanTheTranscriptHolds() {
  var ruler = AgentTranscriptRuler()
  for start in stride(from: 0, to: 5000, by: 50) {
    let rows = AgentTranscriptRows(
      ids: (start..<start + 300).map(String.init), lines: { _ in 2 })
    _ = ruler.space(rows, 0..<300)
    _ = ruler.place(String(start), at: CGRect(x: 0, y: 0, width: 1, height: 50))
    ruler.prune(to: rows)
    #expect(ruler.estimates.count <= 300 && ruler.heights.count <= 300)
  }
}

/// A row let go of before it was laid out in the new width has no height that is known.
@Test func aRulerKeepsNoHeightOfAnotherWidthForARowItLetsGoOf() {
  var ruler = measured([:], laid: 0..<10)
  ruler.forgetMeasures()
  ruler.keepFrames(of: (0..<5).map(String.init))
  #expect((5..<10).allSatisfy { ruler.heights[String($0)] == nil })
}

/// The scroll bar can be let go of where no row is laid out.
@Test func aTranscriptDraggedAmongRowsItHasNotLaidOutLaysOutTheOnesThere() throws {
  let rows = rows(1000)
  var ruler = measured([:], laid: 990..<1000, top: 200_000)
  let atStart = ruler.next(rows, laid: 990..<1000, offset: 0, isPinned: false)
  #expect(atStart?.lowerBound == 0)
  let inside = ruler.next(rows, laid: 990..<1000, offset: 50_000, isPinned: false)
  let middle = try #require(inside)
  #expect(middle.count < 20 && middle.lowerBound > 100 && middle.upperBound < 900)
}

/// Two jumps in one turn: the rows of the first were asked for and are not measured yet when the
/// view is already elsewhere. Nothing reports again once they are.
@Test func aTranscriptMovedAgainBeforeItsRowsAreMeasuredLaysOutTheRowsWhereItIs() throws {
  let rows = rows(100)
  var ruler = measured([:], laid: 90..<100, top: 10_000)
  let first = ruler.next(rows, laid: 90..<100, offset: 0, isPinned: false)
  let start = try #require(first)
  ruler.keepFrames(of: rows.ids[start])
  let next = ruler.next(rows, laid: start, offset: 9_000, isPinned: false)
  let there = try #require(next)
  #expect(there.lowerBound > start.upperBound)
}

@Test func theEndPushingTheViewBackIsNotCountedTwice() {
  // 600 points went from above a view at 1,000, and the content now ends for it at 700.
  #expect(TranscriptScroller.target(now: 700, before: 1000, by: -600, end: 700) == 400)
  // Nothing pushed it: it was still at 1,000, or the person moved it since.
  #expect(TranscriptScroller.target(now: 1000, before: 1000, by: -600, end: 1200) == 400)
  #expect(TranscriptScroller.target(now: 940, before: 1000, by: -600, end: 1200) == 340)
  #expect(TranscriptScroller.target(now: 200, before: 200, by: 300, end: 900) == 500)
}

/// A person 5 points above the end, as a row above grows by 40: the view is moved by 40, and the
/// new height and the new offset may be reported together or one after the other.
@Test(arguments: [false, true], [CGFloat(0), -4, 5])
func aMoveOfTheAppIsNotAScrollOfThePerson(inTwoReports: Bool, scrolled: CGFloat) {
  var moves = TranscriptOwnMoves()
  var pin = AgentTranscriptPin(following: false)
  var now = AgentTranscriptGeometry(contentHeight: 1000, containerHeight: 400, offsetY: 595)
  var next = now
  next.contentHeight = 1040
  moves.add(40)
  let offset = now.offsetY + 40 + scrolled
  if inTwoReports {
    #expect(moves.before(next, from: now, at: offset) == nil)
    now = next
  }
  next.offsetY = offset
  let before = moves.before(next, from: now, at: offset)
  _ = pin.observe(from: before ?? now, to: next, byPerson: true)
  // Only the person's own way down to the end pins it again.
  #expect(pin.isPinned == (scrolled > 0))
  // It is counted once.
  #expect(moves.before(now, from: next, at: now.offsetY) == next)
}

#if os(macOS)
  import AppKit
  import SwiftUI

  /// A transcript of plain rows of many heights, which its estimates know nothing of, in a window
  /// that is never put on screen.
  @MainActor private final class RuledTranscript {
    struct Row: Identifiable {
      let id: String
      var height: CGFloat
    }

    @MainActor @Observable final class Content {
      var rows: [Row]
      /// How much of a row's height its estimate has.
      let estimated: CGFloat
      var width: CGFloat = RuledTranscript.side

      /// From 20 to 400 points, in no order.
      init(_ count: Int, estimated: CGFloat = 0.3) {
        self.estimated = estimated
        rows = (0..<count).map {
          Row(id: "\($0)", height: 20 + CGFloat($0 * 67 % 23) / 22 * 380)
        }
      }

      var ruled: AgentTranscriptRows {
        AgentTranscriptRows(
          ids: rows.map(\.id),
          lines: { [rows, estimated] in Int(rows[$0].height * estimated / 17) + 1 })
      }
    }

    private struct Root: View {
      let content: Content
      let layout: AgentTranscriptLayout
      let place: AgentTranscriptScroll.Place
      @State private var pin: AgentTranscriptPin
      @State private var bottomVisibleId: String?

      init(
        _ content: Content, _ layout: AgentTranscriptLayout, _ place: AgentTranscriptScroll.Place
      ) {
        self.content = content
        self.layout = layout
        self.place = place
        _pin = State(initialValue: .opened(at: place))
      }

      var body: some View {
        let rows = content.ruled
        ScrollViewReader { proxy in
          ScrollView {
            AgentTranscriptStack(layout: layout, rows: rows, place: place) {
            } row: { laid in
              ForEach(content.rows[laid]) { row in
                Color.clear.frame(height: row.height * RuledTranscript.side / content.width)
                  .reportsPlace(row.id, to: layout)
              }
            } footer: {
            }
          }
          .liesAtBottom(opensAtEnd: place == .bottom)
          .startsAtEnd(place == .bottom)
          .scrollPosition(id: $bottomVisibleId, anchor: .bottom)
          .keepsAtBottom(
            proxy, pin: $pin, content: TranscriptContent(rows: rows.ids.count),
            laying: (layout, rows)
          )
          .frame(width: content.width)
          .task { layout.arrive(rows, isPinned: pin.isPinned) }
        }
      }
    }

    static let side: CGFloat = 400
    let content: Content
    let layout = AgentTranscriptLayout()
    private let host: NSView
    private let window: NSWindow
    let scroll: NSScrollView
    /// The rows in view after the first layout, before anything done later has had a turn.
    private(set) var opened: [String: CGFloat] = [:]

    /// `endsAtOnce`: the trip to `place` is over in the turn that lays the view out first.
    init(
      _ content: Content, at place: AgentTranscriptScroll.Place = .bottom, endsAtOnce: Bool = false
    ) async throws {
      self.content = content
      (host, window) = offscreenHost(Root(content, layout, place), side: Self.side)
      host.layoutSubtreeIfNeeded()
      if endsAtOnce { layout.arrive(content.ruled, isPinned: false) }
      scroll = try #require(transcriptScrollView(in: host))
      opened = inView
      try await turns(5)
    }

    func close() { window.contentView = NSView() }

    var offset: CGFloat { scroll.contentView.bounds.origin.y }
    var end: CGFloat { (scroll.documentView?.frame.height ?? 0) - Self.side }

    func turns(_ count: Int = 1) async throws {
      for _ in 0..<count {
        host.layoutSubtreeIfNeeded()
        try await Task.sleep(for: .milliseconds(10))
      }
      host.layoutSubtreeIfNeeded()
    }

    /// The rows in view and where their upper edges are in the viewport.
    var inView: [String: CGFloat] {
      layout.frames.mapValues { $0.offsetBy(dx: 0, dy: -offset) }
        .filter { $0.value.maxY > 0 && $0.value.minY < Self.side }.mapValues(\.minY)
    }

    private func post(_ name: NSNotification.Name) {
      NotificationCenter.default.post(name: name, object: scroll)
    }

    /// As a person scrolls: the scroll view moves, and says so.
    func jump(to y: CGFloat) {
      scroll.contentView.scroll(to: NSPoint(x: 0, y: min(max(0, y), end)))
      scroll.reflectScrolledClipView(scroll.contentView)
      post(NSScrollView.didLiveScrollNotification)
    }

    func live(_ body: () async throws -> Void) async throws {
      post(NSScrollView.willStartLiveScrollNotification)
      try await body()
      post(NSScrollView.didEndLiveScrollNotification)
    }

    /// Gives an event to what watches the person's input, as its monitor would: none is posted.
    func give(_ event: NSEvent?) throws -> Bool {
      func watcher(in view: NSView) -> TranscriptInputView? {
        if let view = view as? TranscriptInputView { return view }
        for child in view.subviews { if let found = watcher(in: child) { return found } }
        return nil
      }
      return try #require(watcher(in: host)).saw(try #require(event))
    }

    func click() throws {
      _ = try give(
        NSEvent.mouseEvent(
          with: .leftMouseDown, location: CGPoint(x: 100, y: 200), modifierFlags: [], timestamp: 0,
          windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1,
          pressure: 1))
    }

    func pageKey(up: Bool) throws -> Bool {
      try give(
        NSEvent.keyEvent(
          with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0,
          windowNumber: window.windowNumber, context: nil, characters: "",
          charactersIgnoringModifiers: "", isARepeat: false, keyCode: up ? 116 : 121))
    }

    /// Scrolls step by step to an end; returns how far a row in view was, at worst, from where its
    /// step should have put it, looked at after each step.
    func drive(by points: CGFloat, before: (Int) -> Void = { _ in }) async throws -> CGFloat {
      var worst: CGFloat = 0
      try await live {
        for step in 1...3000 {
          before(step)
          try await turns()
          let (was, from) = (inView, offset)
          jump(to: from + points)
          let asked = offset - from
          if asked == 0 { return }
          try await turns()
          let moved = layout.frames.mapValues { $0.minY - offset }
          let off = was.compactMap { id, y in moved[id].map { abs($0 - (y - asked)) } }
          // No row in view before is laid out after: the view lost its place.
          worst = max(worst, off.max() ?? .infinity)
        }
      }
      return worst
    }
  }

  /// One after the other: each lays out a whole transcript on the main actor at every step, and all
  /// of them at once would keep it from the other tests, whose waits run out.
  @Suite(.serialized) struct AgentTranscriptViewTests {
    /// Up over rows that are estimated until they are laid out, and down again with rows let go of
    /// above, while the answer grows to many screens: every step moves the rows as far as it says.
    @MainActor @Test(arguments: [false, true])
    func aScrollMovesTheRowsAsFarAsItSaysWhateverIsLaidOutAroundThem(grows: Bool) async throws {
      let transcript = try await RuledTranscript(RuledTranscript.Content(48))
      defer { transcript.close() }
      let content = transcript.content
      let grow: (Int) -> Void = { step in
        if grows && step.isMultiple(of: 2) { content.rows[47].height += 17 }
      }
      #expect(abs(transcript.offset - transcript.end) <= 1)
      #expect(try await transcript.drive(by: -110, before: grow) <= 1, "on the way up")
      #expect(transcript.offset == 0 && transcript.inView["0"] != nil)
      #expect(
        transcript.layout.frames.count < 30, "\(transcript.layout.frames.count) rows laid out")
      if grows { try #require(content.rows[47].height > RuledTranscript.side * 2) }
      #expect(try await transcript.drive(by: 170, before: grow) <= 1, "on the way down")
      #expect(transcript.inView["47"] != nil)
    }

    /// Page Up from the end to the start, over rows that are estimated until then, and back down:
    /// each key moves the rows by a page, and none is taken back while the answer grows.
    @MainActor @Test(arguments: [true, false])
    func aPageKeyMovesTheRowsByAPageAsFarAsTheConversationGoes(waits: Bool) async throws {
      let transcript = try await RuledTranscript(RuledTranscript.Content(60))
      defer { transcript.close() }
      try transcript.click()
      let page = RuledTranscript.side - transcript.scroll.verticalPageScroll
      for up in [true, false] {
        var keys = 0
        while up ? transcript.offset > 0 : transcript.end - transcript.offset > 1, keys < 200 {
          keys += 1
          let was = transcript.inView
          var left: CGFloat { up ? transcript.offset : transcript.end - transcript.offset }
          let isWhole = left >= page
          #expect(try transcript.pageKey(up: up))
          // Held down, the key comes again before the rows of the last one are drawn.
          guard waits || keys.isMultiple(of: 3) || left <= 1 else { continue }
          if up { transcript.content.rows[59].height += 17 }
          try await transcript.turns(3)
          #expect(!transcript.inView.isEmpty, "no row in view after key \(keys)")
          guard waits, isWhole else { continue }
          let now = transcript.layout.frames.filter { was[$0.key] != nil }
          #expect(!now.isEmpty, "the view lost its place at key \(keys)")
          for (id, frame) in now {
            let moved = frame.minY - transcript.offset - was[id, default: 0]
            #expect(abs(moved - (up ? page : -page)) <= 1, "row \(id) at key \(keys)")
          }
        }
        #expect(keys < 200)
        try await transcript.turns(3)
        #expect(transcript.inView[up ? "0" : "59"] != nil)
      }
      // At its end by the person's own keys, it follows the answer again.
      transcript.content.rows[59].height += 100
      try await transcript.turns(60)
      #expect(abs(transcript.end - transcript.offset) <= 1)
    }

    /// The scroll view gets the height of its content a turn after the rows are measured, and until
    /// then it can be short of the row: the trip there is not over before.
    @MainActor @Test func aTripThatEndsBeforeTheScrollViewHasItsHeightStillGetsToItsRow()
      async throws
    {
      let transcript = try await RuledTranscript(
        RuledTranscript.Content(200), at: .row("100"), endsAtOnce: true)
      defer { transcript.close() }
      let frame = try #require(transcript.layout.frames["100"])
      #expect(abs(frame.maxY - transcript.offset - RuledTranscript.side) <= 1)
    }

    /// Higher up, nothing in view moves for what is added: the answer at the end, an older page.
    @MainActor @Test func aTranscriptReadHigherUpStaysWhereItIsWhenRowsAreAddedAroundIt()
      async throws
    {
      let transcript = try await RuledTranscript(
        RuledTranscript.Content(200), at: .row("100"))
      defer { transcript.close() }
      let was = transcript.inView
      try #require(was["100"] != nil)
      transcript.content.rows[199].height += 900
      transcript.content.rows.append(.init(id: "new", height: 300))
      try await transcript.turns(3)
      #expect(transcript.inView.keys.sorted() == was.keys.sorted())
      transcript.content.rows.insert(
        contentsOf: (0..<50).map { .init(id: "older \($0)", height: CGFloat(30 + $0 * 5)) }, at: 0)
      try await transcript.turns(3)
      let now = transcript.inView
      for (id, y) in was { #expect(abs(try #require(now[id]) - y) <= 1, "row \(id)") }
    }

    /// The rows at an edge of those laid out go: the older ones of a long conversation are let go
    /// of, or a turn is taken back. The person goes on reading the rows in view.
    @MainActor @Test(arguments: [true, false])
    func aTranscriptReadHigherUpKeepsItsRowsWhenOthersAroundThemGo(older: Bool) async throws {
      let transcript = try await RuledTranscript(RuledTranscript.Content(200), at: .row("100"))
      defer { transcript.close() }
      let was = transcript.inView
      let laid = transcript.layout.frames.keys.compactMap(Int.init)
      let seen = was.keys.compactMap(Int.init)
      let (first, last) = (try #require(laid.min()), try #require(laid.max()))
      if older {
        try #require(try #require(seen.min()) > first)
        transcript.content.rows.removeSubrange(0...first)
      } else {
        try #require(try #require(seen.max()) < last)
        transcript.content.rows.removeSubrange(last...)
      }
      try await transcript.turns(4)
      let now = transcript.inView
      for (id, y) in was { #expect(abs(try #require(now[id]) - y) <= 1, "row \(id)") }
    }

    /// The report that brings the news lays out nothing else: no other may follow.
    @MainActor @Test(arguments: [true, false])
    func aRowGoneFromAnEdgeLeavesTheRowsInViewLaidOut(first: Bool) throws {
      let rows = rows(200)
      let layout = AgentTranscriptLayout()
      func report(_ rows: AgentTranscriptRows) {
        layout.report(
          AgentTranscriptGeometry(contentHeight: 20_000, containerHeight: 400, offsetY: 10_000),
          of: rows, isPinned: false)
      }
      layout.open(rows, at: .bottom)
      report(rows)
      let laid = layout.rows(rows, from: .bottom)
      for (place, index) in laid.enumerated() {
        let y = 10_200 + (CGFloat(place) - CGFloat(laid.count) / 2) * 112
        layout.placed(rows.ids[index], at: CGRect(x: 0, y: y, width: 1, height: 100))
      }
      let seen = layout.frames.filter { $0.value.maxY > 10_000 && $0.value.minY < 10_400 }.keys
      let gone = first ? laid.lowerBound : laid.upperBound - 1
      try #require(!seen.isEmpty && !seen.contains(rows.ids[gone]))
      var ids = rows.ids
      ids.remove(at: gone)
      let left = AgentTranscriptRows(ids: ids, lines: { _ in 5 })
      report(left)
      let now = Set(ids[layout.rows(left, from: .bottom)])
      #expect(seen.allSatisfy(now.contains))
    }

    /// A drag asks for other rows and is back before they are drawn: the rows on screen never left
    /// it, and do not say again where they are.
    @MainActor @Test func aTranscriptKnowsItsRowsWhenTheViewIsBackBeforeOthersAreDrawn() {
      let rows = rows(300)
      let layout = AgentTranscriptLayout()
      func report(_ y: CGFloat) {
        layout.report(
          AgentTranscriptGeometry(contentHeight: 35_100, containerHeight: 400, offsetY: y),
          of: rows, isPinned: false)
      }
      layout.open(rows, at: .bottom)
      report(34_700)
      for index in layout.rows(rows, from: .bottom) {
        layout.placed("\(index)", at: CGRect(x: 0, y: index * 117, width: 1, height: 105))
      }
      report(2000)
      #expect(layout.frames.isEmpty)
      report(34_700)
      for id in ["297", "298", "299"] { #expect(layout.frames[id] != nil, "row \(id)") }
      // Once the others are drawn, the rows let go of say themselves where they are.
      report(2000)
      _ = layout.rows(rows, from: .bottom)
      report(34_700)
      #expect(layout.frames.isEmpty)
    }

    /// The rows laid out turn out so low that they end 100 points above the viewport, and the
    /// scroll view has nothing new to report.
    @MainActor @Test func aTranscriptWhoseRowsLeaveTheViewportEmptyLooksAgain() async throws {
      let rows = rows(300)
      let layout = AgentTranscriptLayout()
      let geometry = AgentTranscriptGeometry(
        contentHeight: 35_100, containerHeight: 400, offsetY: 17_550)
      layout.open(rows, at: .bottom)
      layout.report(geometry, of: rows, isPinned: false)
      let laid = layout.rows(rows, from: .bottom)
      // Drawn, and no row said where it is: they are asked.
      try await waitUntil { layout.asked == 1 }
      let height = (17_450 - CGFloat(laid.lowerBound) * 117) / CGFloat(laid.count) - 12
      try #require(height > 0)
      for (place, index) in laid.enumerated() {
        let y = CGFloat(laid.lowerBound) * 117 + CGFloat(place) * (height + 12)
        layout.placed("\(index)", at: CGRect(x: 0, y: y, width: 1, height: height))
      }
      try await waitUntil { layout.rows(rows, from: .bottom).upperBound > laid.upperBound }
      // Rows that never answer are not asked for ever.
      for _ in 0..<50 {
        _ = layout.rows(rows, from: .bottom)
        await Task.yield()
      }
      #expect(layout.asked <= 4)
    }

    /// A few points above the end, where a scroll down would follow the answer again, a row above is
    /// drawn taller while the person scrolls: the view is moved with it, and that is not a scroll.
    @MainActor @Test func aSmallScrollUpIsNotTakenBackByARowThatGrowsAboveTheView() async throws {
      let transcript = try await RuledTranscript(RuledTranscript.Content(60))
      defer { transcript.close() }
      let above = try #require(
        transcript.content.rows.lastIndex { row in
          transcript.layout.frames[row.id].map { $0.maxY < transcript.offset - 20 } ?? false
        })
      try await transcript.live {
        transcript.jump(to: transcript.offset - 5)
        try await transcript.turns(2)
        #expect(abs(transcript.end - transcript.offset - 5) <= 1)
        let was = transcript.inView
        transcript.content.rows[above].height += 40
        try await transcript.turns(3)
        #expect(abs(transcript.end - transcript.offset - 5) <= 1)
        for (id, y) in was {
          #expect(abs(try #require(transcript.inView[id]) - y) <= 1, "row \(id)")
        }
        // Both in one turn: what is left of the move is the person's.
        transcript.content.rows[above].height += 40
        transcript.jump(to: transcript.offset - 5)
        try await transcript.turns(3)
        #expect(abs(transcript.end - transcript.offset - 10) <= 1)
        transcript.jump(to: transcript.end)
        try await transcript.turns(2)
      }
      // Back at the end by the person's own scroll, it follows again.
      transcript.content.rows[59].height += 100
      try await transcript.turns(60)
      #expect(abs(transcript.end - transcript.offset) <= 1)
    }

    /// The space left for the rows that are not laid out is drawn again though the same rows are.
    @MainActor @Test func aTranscriptALittleNarrowerLeavesTheSpaceItNowEstimates() async throws {
      let transcript = try await RuledTranscript(RuledTranscript.Content(48))
      defer { transcript.close() }
      _ = try await transcript.drive(by: -300)
      _ = try await transcript.drive(by: 300)
      transcript.content.width = RuledTranscript.side - 10
      try await transcript.turns(4)
      let rows = transcript.content.ruled
      let first = try #require(rows.ids.firstIndex { transcript.layout.frames[$0] != nil })
      try #require(first > 0)
      let edge = try #require(transcript.layout.frames[rows.ids[first]]).minY
      let around = PaneInteriorMetrics.cardVerticalPadding + PaneInteriorMetrics.stackSpacing
      #expect(abs(transcript.layout.space(rows, 0..<first) + around - edge) <= 1)
    }

    /// A trip that was overtaken by another does not end that one when its row is measured.
    @MainActor @Test func aTripToARowIsNotEndedByTheOneBeforeIt() {
      let rows = rows(200)
      let layout = AgentTranscriptLayout()
      func report(_ y: CGFloat) {
        layout.report(
          AgentTranscriptGeometry(contentHeight: 20_000, containerHeight: 400, offsetY: y),
          of: rows, isPinned: false)
      }
      layout.open(rows, at: .bottom)
      report(19_600)
      layout.head(for: "100", of: rows)
      layout.arrive(rows, isPinned: false)
      layout.head(for: "20", of: rows)
      layout.placed("20", at: CGRect(x: 0, y: 2000, width: 1, height: 100))
      let laid = layout.rows(rows, from: .bottom)
      // On the way still: what the view passes on it lays out nothing.
      report(15_000)
      #expect(layout.rows(rows, from: .bottom) == laid)
    }

    /// In a pane made half as wide every row is taller: what was measured before is not kept, and the
    /// rows in view, with the scroll bar's estimate, are measured again.
    @MainActor @Test func aTranscriptOfAnotherWidthForgetsTheHeightsItMeasured() async throws {
      let transcript = try await RuledTranscript(RuledTranscript.Content(48))
      defer { transcript.close() }
      _ = try await transcript.drive(by: -300)
      let known = transcript.layout.heights.count
      try #require(known == 48)
      transcript.content.width = RuledTranscript.side / 2
      try await transcript.turns(4)
      #expect(transcript.layout.heights.count < 24)
      for (id, height) in transcript.layout.heights {
        let row = try #require(transcript.content.rows.first { $0.id == id })
        #expect(abs(height - row.height * 2) <= 1, "row \(id)")
      }
      #expect(!transcript.inView.isEmpty)
      #expect(try await transcript.drive(by: 300) <= 1)
    }

    /// The knob stays where the pointer has it as far as the estimates are right, and the start of
    /// the conversation is reached however wrong they are.
    @MainActor @Test(arguments: [(300, 0.8), (200, 0.3), (300, 0.3), (450, 0.3), (700, 0.3)])
    func aDragOfTheScrollBarShowsRowsAllTheWayToTheFirst(count: Int, estimated: Double)
      async throws
    {
      let transcript = try await RuledTranscript(
        RuledTranscript.Content(count, estimated: estimated))
      defer { transcript.close() }
      var (off, empty, late, back): (CGFloat, Int, Int, Int) = (0, 0, 0, 0)
      var row = Int.max
      try await transcript.live {
        for place in stride(from: 29, through: 0, by: -1) {
          let pointer = CGFloat(place) / 30
          transcript.jump(to: pointer * transcript.end)
          try await transcript.turns(1)
          if transcript.inView.isEmpty { late += 1 }
          try await transcript.turns(3)
          off = max(off, abs(transcript.offset / transcript.end - pointer))
          guard let last = transcript.inView.keys.compactMap(Int.init).max() else {
            empty += 1
            continue
          }
          if last > row { back += 1 }
          row = last
        }
      }
      #expect(empty == 0 && late == 0, "no row in view \(late) and \(empty) times")
      if estimated > 0.5 {
        #expect(back == 0)
        #expect(off < 0.02, "the knob was \(off) of the bar from the pointer")
      }
      #expect(transcript.inView["0"] != nil, "the drag ended at row \(row)")
    }

    /// It opens at the row it was left at in its first layout, with as few rows in a long
    /// conversation as in a short one.
    @MainActor @Test(arguments: [300, 5000])
    func aTranscriptLeftFarUpOpensThereWithTheRowsAroundIt(count: Int) async throws {
      for index in [count / 10, count - 60] {
        let transcript = try await RuledTranscript(
          RuledTranscript.Content(count), at: .row("\(index)"))
        defer { transcript.close() }
        let frame = try #require(transcript.layout.frames["\(index)"])
        #expect(abs(frame.maxY - transcript.offset - RuledTranscript.side) <= 1)
        #expect(transcript.layout.frames.count < 30)
      }
    }

    /// The legacy scroller makes the content narrower a moment after it is laid out, and SwiftUI
    /// then applies the place again. With the overlay scroller nothing follows the first layout: on
    /// macOS 26 the transcript opened at its top. Each in a process of its own, because AppKit takes
    /// the preference up once.
    @Test func aTranscriptLeftHigherUpOpensThereWithTheOverlayScroller() async {
      await #expect(processExitsWith: .success) {
        try await opensAtItsRow(scrollers: "WhenScrolling", .overlay)
      }
    }

    @Test func aTranscriptLeftHigherUpOpensThereWithTheLegacyScroller() async {
      await #expect(processExitsWith: .success) {
        try await opensAtItsRow(scrollers: "Always", .legacy)
      }
    }
  }

  @MainActor private func opensAtItsRow(
    scrollers: String, _ style: NSScroller.Style
  ) async throws {
    UserDefaults.standard.setVolatileDomain(
      ["AppleShowScrollBars": scrollers], forName: UserDefaults.argumentDomain)
    for _ in 1...2 {
      let transcript = try await RuledTranscript(RuledTranscript.Content(200), at: .row("100"))
      defer { transcript.close() }
      #expect(transcript.scroll.scrollerStyle == style)
      let top = RuledTranscript.side - transcript.content.rows[100].height
      for rows in [transcript.opened, transcript.inView] {
        #expect(abs(try #require(rows["100"]) - top) <= 1)
      }
      try await transcript.live {
        transcript.jump(to: transcript.offset - 100)
        try await transcript.turns(5)
      }
      #expect(abs(try #require(transcript.inView["100"]) - top - 100) <= 1)
    }
    // Near the top there is nothing to move, so nothing to report either. The trip there is over all
    // the same, and the person's first scroll is not taken back.
    let transcript = try await RuledTranscript(RuledTranscript.Content(200), at: .row("0"))
    defer { transcript.close() }
    #expect(transcript.offset == 0)
    try await transcript.live {
      transcript.jump(to: 300)
      try await transcript.turns(5)
    }
    #expect(abs(transcript.offset - 300) <= 1)
  }
#endif
