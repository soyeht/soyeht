import CoreGraphics
import Foundation
import SoyehtProtocol
import SwiftUI
import Testing

@testable import SoyehtClient

private func geometry(content: CGFloat, container: CGFloat = 400, offset: CGFloat)
  -> AgentTranscriptGeometry
{
  AgentTranscriptGeometry(contentHeight: content, containerHeight: container, offsetY: offset)
}

/// A transcript as the scroll view reports it: each step is what it reported next, and the pin
/// and its follow budget say whether the view must be taken to its end after that report, as
/// the view's keeper asks them.
private struct Scroller {
  var pin = AgentTranscriptPin()
  var budget = TranscriptFollowBudget()
  var now: AgentTranscriptGeometry
  /// How many times the transcript was taken to its end.
  var followed = 0
  /// How far short of its end each next scroll to the bottom lands (rows not laid out have
  /// estimated heights); none left, it lands on the end.
  var landsShort: [CGFloat] = []
  /// How many reports one report may be followed by before the pin is called a loop.
  static let rounds = TranscriptFollowBudget.limit + 8
  /// What the transcript holds: a report with another height stands for a message written,
  /// unless it says the height was only estimated again.
  var written = TranscriptContent()
  /// When the reports arrive: all at once, unless a test lets time pass.
  var time = ContinuousClock.now

  init(content: CGFloat, container: CGFloat = 400, offset: CGFloat) {
    now = geometry(content: content, container: container, offset: offset)
  }

  /// The scroll view reports `next`; when the pin says to follow, the view scrolls to its end and
  /// reports where it landed. `byPerson` is whether a finger or a wheel is driving it.
  mutating func report(
    content: CGFloat? = nil, container: CGFloat? = nil, offset: CGFloat? = nil,
    byPerson: Bool = false, estimated: Bool = false
  ) {
    if content != nil && !estimated { written.revision += 1 }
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
      guard follows, budget.spend(on: written, at: now, now: time) == .follow else { return }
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

@Test func anOffsetTheScrollViewMovesUpAtRestIsFollowedBack() {
  // Recorded on the first turn of a new conversation: with the content unchanged, the lazy
  // stack moved the offset from 42 to 40, and from 42 to 0, as it measured its rows. Read as a
  // person scrolling up, it released the pin and the answer stayed under the composer.
  var view = Scroller(content: 394, container: 352, offset: 42)
  view.report(offset: 40)
  #expect(view.pin.isPinned)
  #expect(view.showsTheLastLine)
  view.report(offset: 0)
  #expect(view.pin.isPinned)
  #expect(view.showsTheLastLine)
  view.report(content: 900)
  #expect(view.showsTheLastLine)
}

@Test func aRestoredConversationThatArrivesAfterTheViewOpensAtItsEnd() {
  // A relaunch: the pane is drawn empty, then its page of the transcript arrives, and the rows
  // are measured while the offset moves back on its own.
  var view = Scroller(content: 24, container: 352, offset: 0)
  view.report(content: 413, offset: 61)
  view.report(content: 486, offset: 134)
  view.report(content: 3753, offset: 3401)
  view.report(offset: 3394)
  view.report(content: 3753, offset: 1200)
  #expect(view.pin.isPinned)
  #expect(view.showsTheLastLine)
}

@Test func aReconnectThatEmptiesTheTranscriptAndFillsItAgainEndsOnTheLastLine() {
  var view = Scroller(content: 8000, container: 352, offset: 7648)
  view.report(content: 24, offset: 0)
  view.report(content: 7600, offset: 0)
  view.report(content: 7900)
  #expect(view.pin.isPinned)
  #expect(view.showsTheLastLine)
}

@Test func aContentHeightThatIsEstimatedAgainWhileAReplyStreamsKeepsThePin() {
  var view = Scroller(content: 4479, container: 352, offset: 4127)
  view.report(content: 4279, offset: 3900)
  view.report(content: 4463)
  view.report(content: 39308, offset: 4000)
  view.report(content: 12949, offset: 3990)
  #expect(view.pin.isPinned)
  #expect(view.showsTheLastLine)
}

@Test func aScrollViewThatKeepsMovingBackIsNotTakenToItsEndForever() {
  var view = Scroller(content: 1000, offset: 600)
  // Every scroll lands short, somewhere else each time, and the content stays as it is.
  view.landsShort = (1...TranscriptFollowBudget.limit * 2).map { CGFloat(200 - $0 % 40) }
  for report in 1...TranscriptFollowBudget.limit {
    view.time += TranscriptFollowBudget.window
    view.report(offset: 500 - CGFloat(report % 7))
  }
  #expect(view.followed == TranscriptFollowBudget.limit)
  // The next change of the content is followed again.
  view.landsShort = []
  view.report(content: 1040)
  #expect(view.showsTheLastLine)
}

@Test func aContentThatIsEstimatedAgainByEveryScrollIsNotFollowedForEver() {
  // Recorded: each scroll to the end made the lazy stack report a height a little shorter,
  // about ninety scrolls in 200 ms. A height that grows with each scroll does the same.
  for step in [CGFloat(-2), 40] {
    var view = Scroller(content: 5000, offset: 4600)
    var content: CGFloat = 5000
    /// The stack reports `count` more estimates, `apart` from each other.
    func drift(_ count: Int, apart: Duration = .zero) {
      for _ in 1...count {
        view.time += apart
        content += step
        view.report(content: content, offset: content - 408, estimated: true)
      }
    }
    drift(100)
    // Without rest, a height that does not grow is followed a burst at a time.
    #expect(view.followed == (step < 0 ? TranscriptFollowBudget.burst + 1 : 100))
    drift(TranscriptFollowBudget.limit * 2, apart: TranscriptFollowBudget.window)
    #expect(view.followed == TranscriptFollowBudget.limit, "a height moving by \(step)")
    // A message written is followed again, and so is another room.
    view.time += TranscriptFollowBudget.window
    view.report(content: content + 100)
    #expect(view.showsTheLastLine)
    view.report(container: 300)
    #expect(view.showsTheLastLine)
  }
}

@Test func aScrollThatMovesNothingIsNotAskedForEverAgain() {
  var view = Scroller(content: 1000, offset: 600)
  // Recorded: the view is left far from its end and no scroll moves it, while every message
  // written grows the content and so starts the count of its scrolls again.
  view.now.offsetY = 305
  for message in 1...TranscriptFollowBudget.unmovedLimit * 3 {
    view.written.revision += 1
    let next = geometry(content: 1100 + CGFloat(message) * 45, offset: 305)
    let follows = view.pin.observe(from: view.now, to: next, byPerson: false)
    view.now = next
    if follows && view.budget.spend(on: view.written, at: next, now: view.time) == .follow {
      view.followed += 1
    }
  }
  #expect(view.followed == TranscriptFollowBudget.unmovedLimit)
  // Once the view moves, it is followed again.
  view.report(content: view.now.contentHeight + 45, offset: 400)
  #expect(view.showsTheLastLine)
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

@Test func aSlowScrollDownInStepsOfAPointOrLessResumesTheFollowAtTheBottom() {
  var view = Scroller(content: 1000, offset: 600)
  view.report(offset: 570, byPerson: true)
  #expect(!view.pin.isPinned)
  for offset in stride(from: CGFloat(570.5), through: 600, by: 0.5) {
    view.report(offset: offset, byPerson: true)
  }
  #expect(view.pin.isPinned)
  view.report(content: 1060)
  #expect(view.showsTheLastLine)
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

@Test func aTranscriptRestoredToARowThatIsGoneOpensPinnedAtItsEnd() {
  let scroll = AgentTranscriptScroll()
  scroll.record(bottomVisibleId: "7")
  #expect(AgentTranscriptPin.opened(on: scroll, rowIds: ["8", "9"]).isPinned)
  if #available(macOS 15, iOS 18, *) {
    #expect(!AgentTranscriptPin.opened(on: scroll, rowIds: ["7", "8"]).isPinned)
    // Before the rows are there, the saved place is all there is to go by.
    #expect(!AgentTranscriptPin.opened(on: scroll, rowIds: []).isPinned)
  }
}

@Test func aPageOfAssistiveScrollingPassesWholeRowsAndEndsAtTheBottom() {
  let rows = (1...30).map { number in
    AgentTranscriptEntry.message(
      TranscriptMessage(
        localId: "\(number)", generation: 1, seq: "\(number)", role: .assistant, kind: .message,
        text: "A line.", complete: true))
  }
  let page = AgentTranscriptScroll.pageLines
  #expect(AgentTranscriptScroll.page(rows, from: nil, up: true) == .row("\(30 - page)"))
  #expect(AgentTranscriptScroll.page(rows, from: "5", up: true) == .row("1"))
  #expect(AgentTranscriptScroll.page(rows, from: "5", up: false) == .row("\(5 + page)"))
  #expect(AgentTranscriptScroll.page(rows, from: "25", up: false) == .bottom)
  #expect(AgentTranscriptScroll.page([], from: nil, up: true) == .bottom)
  var pin = AgentTranscriptPin()
  pin.release()
  #expect(!pin.isPinned)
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
  // a layout pass are not a person. A wheel or a scroller the phase does not tell is what
  // `TranscriptPersonInput` sees.
  let person = [ScrollPhase.tracking, .interacting, .decelerating].filter(\.isPerson)
  #expect(person.count == 3)
  #expect([ScrollPhase.idle, .animating].allSatisfy { !$0.isPerson })
}

// MARK: What tells that a person is scrolling

@MainActor @Test func aWheelNotchOrAKeyIsThePersonsForAShortWhileAfterIt() {
  let input = TranscriptPersonInput()
  #expect(!input.isActive(at: 10, buttonsDown: false))
  input.note(at: 10)
  #expect(input.isActive(at: 10.2, buttonsDown: false))
  #expect(!input.isActive(at: 10 + TranscriptPersonInput.lingering, buttonsDown: false))
}

@MainActor @Test func aLiveScrollIsThePersonsUntilItEnds() {
  let input = TranscriptPersonInput()
  let (first, second) = (NSObject(), NSObject())
  input.liveScroll(ObjectIdentifier(first), began: true, at: 10)
  input.liveScroll(ObjectIdentifier(first), began: true, at: 11)
  #expect(input.isActive(at: 60, buttonsDown: false))
  // An end whose beginning was not heard ends nothing.
  input.liveScroll(ObjectIdentifier(second), began: false, at: 60)
  #expect(input.isActive(at: 70, buttonsDown: false))
  input.liveScroll(ObjectIdentifier(first), began: false, at: 70)
  #expect(input.isActive(at: 70.1, buttonsDown: false))
  #expect(!input.isActive(at: 71, buttonsDown: false))
}

@MainActor @Test func forgettingDropsAScrollWhoseEndWasNotHeard() {
  let input = TranscriptPersonInput()
  let scroll = NSObject()
  input.liveScroll(ObjectIdentifier(scroll), began: true, at: 10)
  input.holdPointer(at: 10)
  input.forget()
  #expect(!input.isActive(at: 60, buttonsDown: true))
}

@MainActor @Test func aPressedScrollerIsThePersonsWhileTheButtonIsDown() {
  let input = TranscriptPersonInput()
  input.holdPointer(at: 10)
  #expect(input.isActive(at: 30, buttonsDown: true))
  // Released: the offset the drag moved is still reported for a moment.
  #expect(input.isActive(at: 30.1, buttonsDown: false))
  #expect(!input.isActive(at: 31, buttonsDown: false))
}

#if os(macOS)
  @MainActor @Test func pageKeysScrollAndArrowsOnlyWhenNoTextFieldTakesThem() {
    for key: UInt16 in [116, 121, 115, 119] {
      #expect(TranscriptPersonInput.keyScrolls(key, editingText: true))
    }
    for key: UInt16 in [125, 126] {
      #expect(!TranscriptPersonInput.keyScrolls(key, editingText: true))
      #expect(TranscriptPersonInput.keyScrolls(key, editingText: false))
    }
    // A letter or Return types; it moves nothing.
    #expect(!TranscriptPersonInput.keyScrolls(0, editingText: false))
    #expect(!TranscriptPersonInput.keyScrolls(36, editingText: false))
  }
#endif
