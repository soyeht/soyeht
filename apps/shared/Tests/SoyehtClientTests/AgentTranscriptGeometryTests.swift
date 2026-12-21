import CoreGraphics
import SwiftUI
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
  /// How far short of its end each next scroll to the bottom lands (rows not laid out have
  /// estimated heights); none left, it lands on the end.
  var landsShort: [CGFloat] = []
  /// How many reports one report may be followed by before the pin is called a loop.
  static let rounds = 10

  init(content: CGFloat, container: CGFloat = 400, offset: CGFloat) {
    now = geometry(content: content, container: container, offset: offset)
  }

  /// The scroll view reports `next`; when the pin says to follow, the view scrolls to its end and
  /// reports where it landed. `byPerson` is whether a finger or a wheel is driving it.
  mutating func report(
    content: CGFloat? = nil, container: CGFloat? = nil, offset: CGFloat? = nil,
    byPerson: Bool = false
  ) {
    var next = geometry(
      content: content ?? now.contentHeight, container: container ?? now.containerHeight,
      offset: offset ?? now.offsetY)
    for round in 0...Self.rounds {
      if round == Self.rounds {
        Issue.record("the transcript was still asked to follow after \(Self.rounds) rounds")
        return
      }
      let follows = pin.observe(from: now, to: next, byPerson: byPerson)
      now = next
      guard follows else { return }
      followed += 1
      next = now
      next.offsetY = now.maxOffsetY - (landsShort.isEmpty ? 0 : landsShort.removeFirst())
      if next == now { return }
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
  view.report(offset: 500, byPerson: true)
  #expect(!view.pin.isPinned)
  // The switch is done: the conversation is read from its end.
  view.pin.repin()
  view.report(content: 1500)
  #expect(view.showsTheLastLine)
}

@Test func whatThePersonSendsPinsTheTranscriptFromHigherUp() {
  var view = Scroller(content: 2000, offset: 600)
  view.report(offset: 400, byPerson: true)
  view.report(content: 2040)
  #expect(!view.showsTheLastLine)
  view.pin.repin()
  view.report(content: 2100)
  #expect(view.showsTheLastLine)
}

// MARK: The person scrolling

@Test func scrollingUpStopsTheFollow() {
  var view = Scroller(content: 1000, offset: 600)
  view.report(offset: 560, byPerson: true)
  #expect(!view.pin.isPinned)
  view.report(content: 1060)
  view.report(content: 1120)
  #expect(view.followed == 0)
  #expect(view.now.offsetY == 560)
}

@Test func scrollingUpWhileTheReplyGrowsInTheSameReportStopsTheFollow() {
  var view = Scroller(content: 1000, offset: 600)
  view.report(content: 1060, offset: 540, byPerson: true)
  #expect(!view.pin.isPinned)
  #expect(view.followed == 0)
}

@Test func comingBackToTheBottomResumesTheFollow() {
  var view = Scroller(content: 1000, offset: 600)
  view.report(offset: 300, byPerson: true)
  view.report(content: 1040)
  #expect(!view.pin.isPinned)
  view.report(offset: 450, byPerson: true)
  #expect(!view.pin.isPinned)
  view.report(offset: 636, byPerson: true)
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
  view.report(offset: 620, byPerson: true)
  view.report(offset: 608, byPerson: true)
  view.report(offset: 600, byPerson: true)
  #expect(view.pin.isPinned)
}

@Test func aScrollDownThatStopsShortOfTheEndDoesNotPin() {
  var view = Scroller(content: 1000, offset: 600)
  view.report(offset: 400, byPerson: true)
  view.report(offset: 500, byPerson: true)
  #expect(!view.pin.isPinned)
}

// MARK: Only a person releases the pin (replays of the recorded failures)

@Test func theFirstLayoutAtOffsetZeroWithGrowingContentFollowsTheNewestLine() {
  // A pane made from the new-pane draft: the view reports an empty transcript at offset 0, then
  // the prompt, the thought, the tools and the answer arrive while it stays at the top.
  var view = Scroller(content: 0, offset: 0)
  for content: CGFloat in [120, 380, 520, 760, 1100, 1400] {
    view.report(content: content)
    #expect(view.pin.isPinned)
  }
  #expect(view.showsTheLastLine)
}

@Test func aScrollToTheBottomThatLandsShortIsAskedAgainByTheReportOfWhereItLanded() {
  var view = Scroller(content: 300, offset: 0)
  // Estimated row heights: the scroll lands 180 pt short, then 60 pt short, then on the end.
  view.landsShort = [180, 60]
  view.report(content: 1400)
  #expect(view.showsTheLastLine)
  #expect(view.pin.isPinned)
}

@Test func theFinalAnswerThatLandsShortAtIdleStillEndsOnTheLastLine() {
  var view = Scroller(content: 1000, offset: 600)
  view.landsShort = [150]
  // The last report before idle is the answer's last chunk; no other change follows it.
  view.report(content: 1180)
  #expect(view.showsTheLastLine)
}

@Test func aThoughtRowCollapsingAboveTheViewportKeepsThePinWhateverTheOffsetDoes() {
  var view = Scroller(content: 1800, offset: 1000)
  view.landsShort = [400]
  view.report(content: 1900)
  // The view is 400 pt short of the end when a "Thought" row above it collapses by 200 pt and the
  // scroll view moves its own offset up with it (not a person: `byPerson` is false).
  view.report(content: 1700)
  view.report(offset: 900)
  #expect(view.pin.isPinned)
  #expect(view.showsTheLastLine)
}

@Test func contentShrinkingThenTheOffsetMovingInALaterReportKeepsThePin() {
  var view = Scroller(content: 1000, offset: 600)
  view.report(content: 700)
  view.report(offset: 250)
  #expect(view.pin.isPinned)
  view.report(content: 760)
  #expect(view.showsTheLastLine)
}

@Test func theViewportShrinkingWhileTheReplyStreamsKeepsTheLastLineAboveIt() {
  var view = Scroller(content: 1000, container: 400, offset: 600)
  for step in 1...8 {
    // The composer grows with a long draft and the reply grows with it.
    view.report(content: 1000 + CGFloat(step) * 30, container: 400 - CGFloat(step) * 15)
    #expect(view.pin.isPinned)
    #expect(view.showsTheLastLine)
  }
}

@Test func aNarrowPaneWhoseRowsWrapIntoMoreLinesIsFollowedToTheEnd() {
  var view = Scroller(content: 600, container: 260, offset: 340)
  // The pane is made narrower: every row wraps, the content doubles and the room does not change.
  view.landsShort = [220]
  view.report(content: 1250)
  view.report(content: 1260)
  #expect(view.showsTheLastLine)
  #expect(view.pin.isPinned)
}

@Test func aPersonScrollingUpWhileTheReplyStreamsStillReleasesThePin() {
  var view = Scroller(content: 1000, offset: 600)
  view.report(content: 1030)
  view.report(content: 1030, offset: 560, byPerson: true)
  #expect(!view.pin.isPinned)
  view.report(content: 1060)
  #expect(view.now.offsetY == 560)
}

@Test func anOffsetThatMovesUpAtRestIsAPersonWhateverThePhaseSays() {
  // A line-unit wheel, a click in the scrollbar track, PageUp, VoiceOver: SwiftUI may report the
  // phase as idle or animating. At the end and not settling, a move up is a person.
  var view = Scroller(content: 1000, offset: 600)
  view.report(offset: 560)
  #expect(!view.pin.isPinned)
  view.report(content: 1060)
  #expect(view.followed == 0)
}

@Test func anOffsetThatMovesUpWhileSettlingIsTheScrollViewAndNotAPerson() {
  var view = Scroller(content: 1000, offset: 600)
  // A row above collapses: the content shrinks under the offset (the view is settling), and the
  // scroll view moves its own offset in a report of its own.
  view.report(content: 700)
  #expect(view.pin.isSettling)
  view.report(offset: 250)
  #expect(view.pin.isPinned)
  #expect(view.showsTheLastLine)
  #expect(!view.pin.isSettling)
}

@Test func aScrollToTheEndThatIsAskedForIsSettlingUntilTheEndIsShown() {
  var view = Scroller(content: 2000, offset: 600)
  view.pin.repin()
  #expect(view.pin.isSettling)
  view.landsShort = [120]
  view.report(offset: 640)
  #expect(view.showsTheLastLine)
  #expect(!view.pin.isSettling)
}

@Test func aSlowScrollUpInStepsOfAPointOrLessReleasesThePinAndIsNeverPulledBack() {
  var view = Scroller(content: 1000, offset: 600)
  // The last point before the end is the rounding the scroll to the bottom leaves: not yet a
  // scroll away from it.
  view.report(offset: 599.5, byPerson: true)
  #expect(view.pin.isPinned)
  for offset in stride(from: CGFloat(599), through: 596, by: -0.5) {
    view.report(offset: offset, byPerson: true)
  }
  #expect(!view.pin.isPinned)
  #expect(view.followed == 0)
  #expect(view.now.offsetY == 596)
}

@Test func aPersonIsNeverFollowedWhilePinned() {
  var view = Scroller(content: 1000, offset: 600)
  view.report(content: 1040, byPerson: true)
  #expect(view.followed == 0)
  view.report(content: 1080)
  #expect(view.showsTheLastLine)
}

@Test func aTranscriptOpenedWhereThePersonLeftItHigherUpIsNotTakenToItsEnd() {
  var view = Scroller(content: 2000, offset: 600)
  view.pin = AgentTranscriptPin(following: false)
  // The restoration scrolls to the row the person left, and the rows measured on the way change
  // the content.
  view.report(content: 2040)
  view.report(content: 2100, offset: 650)
  #expect(view.followed == 0)
  #expect(!view.showsTheLastLine)
}

@Test func aTranscriptOpenedAtItsEndOrOnASystemThatDoesNotReportIsPinned() {
  #expect(AgentTranscriptPin.opened(at: .bottom).isPinned)
  if #available(macOS 15, iOS 18, *) {
    #expect(!AgentTranscriptPin.opened(at: .row("7")).isPinned)
  } else {
    #expect(AgentTranscriptPin.opened(at: .row("7")).isPinned)
  }
}

@available(macOS 15, iOS 18, *)
@Test func theScrollPhasesOfAFingerAreAPersonAndTheOthersAreNot() {
  // Only what a finger or a trackpad's momentum drives; the scroll the transcript asked for and
  // a layout pass are not a person. A wheel or a scrollbar the phase does not tell is covered by
  // the rule of a move up at rest.
  let person = [ScrollPhase.tracking, .interacting, .decelerating].filter(\.isPerson)
  #expect(person.count == 3)
  #expect([ScrollPhase.idle, .animating].allSatisfy { !$0.isPerson })
}
