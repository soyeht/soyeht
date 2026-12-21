import CoreGraphics
import Testing

@testable import SoyehtClient

private func geometry(content: CGFloat, container: CGFloat = 400, offset: CGFloat)
  -> AgentTranscriptGeometry
{
  AgentTranscriptGeometry(contentHeight: content, containerHeight: container, offsetY: offset)
}

/// A transcript as the scroll view reports it: each step is what it reported next, and the pin
/// says whether the view must be taken to its end after that report.
private struct Scroller {
  var pin = AgentTranscriptPin()
  var now: AgentTranscriptGeometry
  /// How many times the transcript was taken to its end.
  var followed = 0

  init(content: CGFloat, container: CGFloat = 400, offset: CGFloat) {
    now = geometry(content: content, container: container, offset: offset)
  }

  /// The scroll view reports `next`; when the pin says to follow, the view scrolls to its end.
  mutating func report(content: CGFloat? = nil, container: CGFloat? = nil, offset: CGFloat? = nil) {
    let next = geometry(
      content: content ?? now.contentHeight, container: container ?? now.containerHeight,
      offset: offset ?? now.offsetY)
    let follows = pin.observe(from: now, to: next)
    now = next
    if follows {
      followed += 1
      now.offsetY = now.maxOffsetY
    }
  }

  var showsTheLastLine: Bool { now.distanceFromBottom <= AgentTranscriptPin.settledDistance }
}

// MARK: The last line is whole above the composer

@Test func aLongAnswerLeavesItsLastLineWholeAboveTheComposer() {
  var view = Scroller(content: 1000, offset: 600)
  // The last row is laid out again a line taller (20 pt: inside any tolerance for being "at the
  // bottom") and the view must still end on its last line, not half a line short of it.
  view.report(content: 1020)
  #expect(view.showsTheLastLine)
  view.report(content: 1040)
  #expect(view.showsTheLastLine)
  view.report(content: 1052)
  #expect(view.showsTheLastLine)
}

@Test func aTranscriptAlreadyAtItsEndHasNothingToFollow() {
  var view = Scroller(content: 1000, offset: 600)
  view.report(offset: 600)
  view.report(container: 400)
  #expect(view.followed == 0)
}

@Test func theComposerGrowingKeepsTheLastLineAboveIt() {
  var view = Scroller(content: 1000, container: 400, offset: 600)
  view.report(container: 340)
  #expect(view.showsTheLastLine)
  view.report(container: 380)
  #expect(view.showsTheLastLine)
}

// MARK: Following while a reply streams in

@Test func aStreamingReplyIsFollowedChunkAfterChunk() {
  var view = Scroller(content: 1000, offset: 600)
  for chunk in 1...40 {
    view.report(content: 1000 + CGFloat(chunk) * 7)
    #expect(view.showsTheLastLine)
  }
  #expect(view.pin.isPinned)
}

@Test func rowsMeasuredWhileTheScrollToTheEndRunsDoNotLoseTheFollow() {
  // A message arrived and the view is on its way to the estimated end, 150 pt short of it.
  var view = Scroller(content: 1000, offset: 450)
  view.report(offset: 500)
  #expect(view.pin.isPinned)
  // The rows under it are measured, and the content grows while the scroll is still running.
  view.report(content: 1180)
  #expect(view.pin.isPinned)
  #expect(view.showsTheLastLine)
  // The next chunk of the reply is still followed.
  view.report(content: 1200)
  #expect(view.showsTheLastLine)
}

// MARK: Following after the rows are replaced

@Test func aHarnessSwitchThatReplacesTheRowsIsFollowedFromItsFirstPage() {
  var view = Scroller(content: 2000, offset: 1600)
  // The conversation is cleared: the content is shorter than the pane, then rows come back.
  view.report(content: 300, offset: 0)
  #expect(view.pin.isPinned)
  view.report(content: 900)
  #expect(view.showsTheLastLine)
  view.report(content: 1400)
  #expect(view.showsTheLastLine)
  #expect(view.pin.isPinned)
}

@Test func aHarnessSwitchPinsATranscriptThePersonHadLeftHigherUp() {
  var view = Scroller(content: 2000, offset: 600)
  view.report(offset: 500)
  #expect(!view.pin.isPinned)
  // The switch is done: the conversation is read from its end.
  view.pin.repin()
  view.report(content: 1500)
  #expect(view.showsTheLastLine)
}

@Test func whatThePersonSendsPinsTheTranscriptFromHigherUp() {
  var view = Scroller(content: 2000, offset: 600)
  view.report(offset: 400)
  view.report(content: 2040)
  #expect(!view.showsTheLastLine)
  view.pin.repin()
  view.report(content: 2100)
  #expect(view.showsTheLastLine)
}

// MARK: The person scrolling

@Test func scrollingUpStopsTheFollow() {
  var view = Scroller(content: 1000, offset: 600)
  view.report(offset: 560)
  #expect(!view.pin.isPinned)
  view.report(content: 1060)
  view.report(content: 1120)
  #expect(view.followed == 0)
  #expect(view.now.offsetY == 560)
}

@Test func scrollingUpWhileTheReplyGrowsInTheSameReportStopsTheFollow() {
  var view = Scroller(content: 1000, offset: 600)
  view.report(content: 1060, offset: 540)
  #expect(!view.pin.isPinned)
  #expect(view.followed == 0)
}

@Test func comingBackToTheBottomResumesTheFollow() {
  var view = Scroller(content: 1000, offset: 600)
  view.report(offset: 300)
  view.report(content: 1040)
  #expect(!view.pin.isPinned)
  view.report(offset: 450)
  #expect(!view.pin.isPinned)
  view.report(offset: 636)
  #expect(view.pin.isPinned)
  view.report(content: 1100)
  #expect(view.showsTheLastLine)
}

@Test func theRoomGrowingClampsTheOffsetWithoutLettingGoOfTheFollow() {
  var view = Scroller(content: 1000, container: 340, offset: 660)
  // The composer shrinks: the room grows and the scroll view moves the offset up by itself.
  view.report(container: 400, offset: 600)
  #expect(view.pin.isPinned)
}

@Test func theBounceAtTheEndIsNotTheLeavingOfIt() {
  var view = Scroller(content: 1000, offset: 600)
  view.report(offset: 620)
  view.report(offset: 608)
  view.report(offset: 600)
  #expect(view.pin.isPinned)
}

@Test func aScrollDownThatStopsShortOfTheEndDoesNotPin() {
  var view = Scroller(content: 1000, offset: 600)
  view.report(offset: 400)
  view.report(offset: 500)
  #expect(!view.pin.isPinned)
}
