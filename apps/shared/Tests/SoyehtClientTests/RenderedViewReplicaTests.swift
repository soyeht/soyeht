import Foundation
import Observation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

private typealias Fixture = RenderedViewFixture

/// A replica whose pane `p` is shown by the returned owner.
@MainActor private func shown(beat: Duration = .seconds(60)) -> (
  RenderedViewReplica, RenderedViewOwner
) {
  let replica = RenderedViewReplica(beatInterval: beat)
  let owner = RenderedViewOwner()
  #expect(replica.attach(owner, paneId: "p"))
  return (replica, owner)
}

// MARK: The cursor

@MainActor @Test func theFirstReadAsksForTheWholeViewAndThePageSizeTheContractAllows() throws {
  let (replica, _) = shown()
  let params = try #require(replica.nextRead(of: "p"))
  #expect(params.afterSeq == nil && params.epoch == nil)
  #expect(params.limit == UInt32(ProtocolLimits.renderedViewPageItems))
}

@MainActor @Test func aPageThatStopsEarlyContinuesFromItsLastItemAndNotFromLastSeq() throws {
  let (replica, _) = shown()
  let first = Fixture.page(
    items: [Fixture.item("a", seq: 1), Fixture.item("b", seq: 2)], lastSeq: 9, hasMore: true)
  #expect(try replica.apply(first) == .more)
  var params = try #require(replica.nextRead(of: "p"))
  #expect(params.afterSeq == "2", "lastSeq 9 would skip the items the page left out")
  #expect(params.epoch == "e1")

  let last = Fixture.page(
    items: [Fixture.item("c", seq: 5), Fixture.item("d", seq: 9)], lastSeq: 9)
  #expect(try replica.apply(last) == .done)
  #expect(Fixture.ids(replica.view(of: "p")) == ["a", "b", "c", "d"])
  params = try #require(replica.nextRead(of: "p"))
  #expect(params.afterSeq == "9", "with no more pages lastSeq is the cursor")
}

@MainActor @Test func aPageWithNoMoreAndNoItemsMovesTheCursorToLastSeq() throws {
  let (replica, _) = shown()
  _ = try replica.apply(Fixture.page(items: [Fixture.item("a", seq: 1)]))
  _ = try replica.apply(Fixture.page(items: [], lastSeq: 4))
  #expect(try #require(replica.nextRead(of: "p")).afterSeq == "4")
}

@MainActor @Test func anEmptyPagePublishesAChangeOnlyWhenSomethingDiffers() throws {
  let (replica, _) = shown()
  _ = try replica.apply(Fixture.page(items: [Fixture.item("a", seq: 1)]))

  func publishes(_ page: PaneViewPage) throws -> Bool {
    nonisolated(unsafe) var changed = false
    withObservationTracking {
      _ = replica.view(of: "p")
    } onChange: {
      changed = true
    }
    #expect(try replica.apply(page) == .done)
    return changed
  }

  #expect(try !publishes(Fixture.page(items: [], lastSeq: 1)))
  #expect(try publishes(Fixture.page(state: .unreadable, items: [], lastSeq: 1)))
}

@MainActor @Test func aPageThatSaysMoreWithNoItemsCannotKeepTheReaderLooping() throws {
  let (replica, _) = shown()
  let empty = Fixture.page(items: [], lastSeq: 4, hasMore: true)
  #expect(try replica.apply(empty) == .done)
}

@MainActor @Test func anItemThatChangedKeepsItsPlaceAndTakesTheNewVersion() throws {
  let (replica, _) = shown()
  _ = try replica.apply(
    Fixture.page(items: [
      Fixture.call("t", seq: 1, status: .in_progress), Fixture.item("a", seq: 2),
    ]))
  _ = try replica.apply(
    Fixture.page(items: [Fixture.call("t", seq: 3, order: 1, status: .completed)]))
  let view = replica.view(of: "p")
  #expect(Fixture.ids(view) == ["t", "a"], "drawn by order, the seq the item first had")
  #expect(view.items[0].tool?.status == .completed)
  #expect(view.latestRevision == 3, "the furthest row written, not the last row's")
}

@MainActor @Test func aVersionOlderThanTheOneHeldIsNotTakenOverIt() throws {
  let (replica, _) = shown()
  _ = try replica.apply(
    Fixture.page(items: [Fixture.call("t", seq: 5, order: 1, status: .completed)]))
  _ = try replica.apply(
    Fixture.page(items: [Fixture.call("t", seq: 2, order: 1, status: .in_progress)], lastSeq: 5))
  #expect(replica.view(of: "p").items[0].tool?.status == .completed)
}

@MainActor @Test func resetReplacesEverythingAndTakesThePageWhole() throws {
  let (replica, _) = shown()
  _ = try replica.apply(
    Fixture.page(items: [Fixture.item("a", seq: 1), Fixture.item("b", seq: 2)], earlier: true))
  let again = Fixture.page(items: [Fixture.item("x", seq: 1)], reset: true)
  #expect(try replica.apply(again) == .done)
  let view = replica.view(of: "p")
  #expect(Fixture.ids(view) == ["x"])
  #expect(!view.earlier, "what the reset page says, not what was held")
}

@MainActor @Test func aPageOfAnotherEpochThatIsNotAResetStartsTheViewOver() throws {
  let (replica, _) = shown()
  _ = try replica.apply(Fixture.page(items: [Fixture.item("a", seq: 1)]))
  let other = Fixture.page(epoch: "e2", items: [Fixture.item("z", seq: 7)])
  #expect(try replica.apply(other) == .restart)
  #expect(
    replica.view(of: "p").items.isEmpty, "items above an afterSeq of another view are not its rest")
  let params = try #require(replica.nextRead(of: "p"))
  #expect(params.afterSeq == nil && params.epoch == nil, "the next read takes the whole view")
  #expect(
    try replica.apply(Fixture.page(epoch: "e2", items: [Fixture.item("z", seq: 7)])) == .done)
  #expect(Fixture.ids(replica.view(of: "p")) == ["z"])
}

@MainActor @Test func aStaleCursorAfterAnEngineRestartIsAnsweredWithAResetThatTheClientTakes()
  throws
{
  let (replica, _) = shown()
  _ = try replica.apply(
    Fixture.page(items: (1...5).map { Fixture.item("old\($0)", seq: UInt64($0)) }))
  #expect(try #require(replica.nextRead(of: "p")).afterSeq == "5")
  // The engine numbers again from 1 under a new epoch, and says so.
  let restarted = Fixture.page(
    epoch: "e2", items: [Fixture.item("new1", seq: 1), Fixture.item("new2", seq: 2)],
    reset: true)
  #expect(try replica.apply(restarted) == .done)
  #expect(Fixture.ids(replica.view(of: "p")) == ["new1", "new2"])
  let params = try #require(replica.nextRead(of: "p"))
  #expect(params.afterSeq == "2" && params.epoch == "e2")
}

@MainActor @Test func aResetPageThatStopsEarlyIsFollowedByTheRestOfTheNewView() throws {
  let (replica, _) = shown()
  _ = try replica.apply(Fixture.page(items: [Fixture.item("old", seq: 8)]))
  let head = Fixture.page(
    epoch: "e2", items: [Fixture.item("n1", seq: 1)], lastSeq: 3, hasMore: true, reset: true)
  #expect(try replica.apply(head) == .more)
  _ = try replica.apply(
    Fixture.page(epoch: "e2", items: [Fixture.item("n3", seq: 3)], lastSeq: 3))
  #expect(Fixture.ids(replica.view(of: "p")) == ["n1", "n3"])
}

@MainActor @Test func aPageWhoseNumbersAreNotNumbersIsRefusedAndHoldsNothing() throws {
  let (replica, _) = shown()
  var bad = Fixture.item("a", seq: 1)
  bad.seq = "one"
  #expect(throws: ClientFailure.self) { try replica.apply(Fixture.page(items: [bad], lastSeq: 1)) }
  #expect(replica.view(of: "p").items.isEmpty)
}

@MainActor @Test func aPageThatGoesNoFurtherThanItsCursorDoesNotKeepTheReaderLooping() throws {
  let (replica, _) = shown()
  _ = try replica.apply(Fixture.page(items: [Fixture.item("a", seq: 4)]))
  let backwards = Fixture.page(items: [Fixture.item("b", seq: 3)], lastSeq: 9, hasMore: true)
  #expect(try replica.apply(backwards) == .done)
  #expect(try #require(replica.nextRead(of: "p")).afterSeq == "4", "the cursor did not move back")
}

@MainActor @Test func aPageOfAReadSentWithAnotherCursorIsDroppedAndTheViewKeepsItsOwn() throws {
  let (replica, owner) = shown()
  _ = try replica.apply(Fixture.page(items: [Fixture.item("a", seq: 3)]))
  let sent = try #require(replica.nextRead(of: "p"))
  #expect(sent.afterSeq == "3")

  // The view is shown again while that read is in flight: an empty view with no cursor.
  #expect(replica.detach(owner, paneId: "p"))
  #expect(replica.attach(owner, paneId: "p"))
  let tail = Fixture.page(items: [Fixture.item("d", seq: 4)])
  #expect(try replica.apply(tail, answering: sent) == .stale)
  let view = replica.view(of: "p")
  #expect(view.items.isEmpty && view.status == .loading, "a tail is not the view")
  #expect(try #require(replica.nextRead(of: "p")).afterSeq == nil)
}

// MARK: The bound

@MainActor @Test func theViewHoldsNoMoreItemsThanTheEngineWindowAndLetsTheOldestGo() throws {
  let (replica, _) = shown()
  let window = ProtocolLimits.renderedViewWindowItems
  let total = window + 30
  var next = 1
  while next <= total {
    let end = min(next + 199, total)
    let items = (next...end).map { Fixture.item("i\($0)", seq: UInt64($0)) }
    _ = try replica.apply(Fixture.page(items: items, lastSeq: UInt64(total), hasMore: end < total))
    next = end + 1
  }
  let view = replica.view(of: "p")
  #expect(view.items.count == window)
  #expect(view.items.first?.localId == "i31", "the oldest 30 went")
  #expect(view.items.last?.localId == "i\(total)")
  #expect(view.earlier, "the view says there is history it does not hold")
}

@MainActor @Test func whatTheEngineSaysIsEarlierStaysSaidAfterLaterPages() throws {
  let (replica, _) = shown()
  _ = try replica.apply(
    Fixture.page(items: [Fixture.item("a", seq: 1)], lastSeq: 2, hasMore: true, earlier: true))
  _ = try replica.apply(Fixture.page(items: [Fixture.item("b", seq: 2)]))
  #expect(replica.view(of: "p").earlier)
}

// MARK: The status

@MainActor @Test func theStatusIsWhatTheEngineSaidAndLoadingBeforeItSaysAnything() throws {
  let (replica, _) = shown()
  #expect(replica.view(of: "p").status == .loading)
  for (state, status) in [
    (RenderedViewState.unbound, RenderedViewStatus.unbound), (.pending, .pending),
    (.live, .live), (.unreadable, .unreadable), (.unknown("later"), .unknown("later")),
  ] {
    _ = try replica.apply(Fixture.page(state: state, items: [], lastSeq: 0))
    #expect(replica.view(of: "p").status == status)
  }
}

@MainActor @Test func aFailedReadIsUnavailableWhenNothingWasSaidAndKeepsTheStateWhenSomethingWas()
  throws
{
  let (replica, _) = shown()
  replica.noteFailure(of: "p")
  #expect(replica.view(of: "p").status == .unavailable)

  _ = try replica.apply(Fixture.page(state: .live, items: [Fixture.item("a", seq: 1)]))
  #expect(replica.view(of: "p").status == .live)
  replica.noteFailure(of: "p")
  let view = replica.view(of: "p")
  #expect(view.status == .live && view.readFailed && view.items.count == 1)
  _ = try replica.apply(Fixture.page(items: [], lastSeq: 1))
  #expect(!replica.view(of: "p").readFailed, "the next answer clears it")
}

@MainActor @Test func ignoredRecordsSayTheViewMayBeIncomplete() throws {
  let (replica, _) = shown()
  _ = try replica.apply(Fixture.page(items: [], lastSeq: 0, ignored: 0))
  #expect(!replica.view(of: "p").mayBeIncomplete)
  _ = try replica.apply(Fixture.page(items: [], lastSeq: 0, ignored: 3))
  #expect(replica.view(of: "p").mayBeIncomplete)
}

// MARK: Who reads

@MainActor @Test func theViewGoesWithTheLastOwnerAndAPageForItIsDropped() throws {
  let replica = RenderedViewReplica(beatInterval: .seconds(60))
  let (first, second) = (RenderedViewOwner(), RenderedViewOwner())
  #expect(replica.attach(first, paneId: "p"))
  #expect(!replica.attach(second, paneId: "p"), "only the first view starts the reading")
  _ = try replica.apply(Fixture.page(items: [Fixture.item("a", seq: 1)]))

  #expect(!replica.detach(first, paneId: "p"), "the other view still shows the pane")
  #expect(replica.view(of: "p").items.count == 1)
  #expect(replica.detach(second, paneId: "p"))
  #expect(replica.view(of: "p").items.isEmpty && replica.nextRead(of: "p") == nil)
  #expect(try replica.apply(Fixture.page(items: [Fixture.item("b", seq: 2)])) == .dropped)
  #expect(replica.view(of: "p").items.isEmpty)
  #expect(!replica.detach(second, paneId: "p"), "going twice ends nothing")
}

@MainActor @Test func aPaneThatCamePlaysNoOneElsesPage() throws {
  let (replica, _) = shown()
  let other = Fixture.page("elsewhere", items: [Fixture.item("a", seq: 1)])
  #expect(try replica.apply(other) == .dropped)
  #expect(replica.view(of: "elsewhere").items.isEmpty)
}

// MARK: The events

@MainActor @Test func aChangeIsReadWhenItsLastSeqOrStateIsNotWhatIsHeld() throws {
  let (replica, _) = shown()
  let event = { (state: RenderedViewState, last: UInt64) in
    PaneViewChangedEvent(paneId: "p", state: state, lastSeq: String(last))
  }
  #expect(replica.noteChange(event(.live, 0)), "nothing was read yet")
  _ = try replica.apply(Fixture.page(items: [Fixture.item("a", seq: 3)]))
  #expect(!replica.noteChange(event(.live, 3)), "the view holds it all")
  #expect(replica.noteChange(event(.live, 4)))
  #expect(replica.noteChange(event(.live, 1)), "a lastSeq below the held one is another view")
  #expect(replica.noteChange(event(.unreadable, 3)))
  #expect(replica.view(of: "p").status == .unreadable, "the state shows before the read answers")
}

@MainActor @Test func aChangeOfAPaneNobodyShowsIsNotRead() {
  let replica = RenderedViewReplica(beatInterval: .seconds(60))
  #expect(!replica.noteChange(PaneViewChangedEvent(paneId: "p", state: .live, lastSeq: "4")))
}

@MainActor @Test func aChangeForAViewThatIsNotStartedReadsOnceAndNotAgainOnceStarted() throws {
  let (replica, _) = shown()
  let same = PaneViewChangedEvent(paneId: "p", state: .live, lastSeq: "3")
  _ = try replica.apply(
    Fixture.page(items: [Fixture.item("a", seq: 3)], started: false, idle: false))
  #expect(replica.noteChange(same), "a view not started yet reads once when the prompt is found")
  _ = try replica.apply(Fixture.page(items: [], lastSeq: 3, started: true, idle: true))
  #expect(!replica.noteChange(same), "a view that is started does not read for every event")
}

// MARK: The beat

@MainActor @Test func theBeatReadsWhileTheViewIsShownAndStopsWhenItIsNot() async throws {
  let (replica, owner) = shown(beat: .milliseconds(10))
  var beats = 0
  replica.startBeat("p") { beats += 1 }
  await settle { beats >= 3 }
  #expect(beats >= 3)

  #expect(replica.detach(owner, paneId: "p"))
  let stopped = beats
  try await Task.sleep(for: .milliseconds(80))
  #expect(beats == stopped, "a pane nobody shows is not read")
}

@MainActor @Test func aDisconnectStopsTheBeatAndKeepsWhatTheViewHolds() async throws {
  let (replica, _) = shown(beat: .milliseconds(10))
  _ = try replica.apply(Fixture.page(items: [Fixture.item("a", seq: 1)]))
  var beats = 0
  replica.startBeat("p") { beats += 1 }
  replica.cancelInFlight()
  try await Task.sleep(for: .milliseconds(80))
  #expect(beats == 0)
  #expect(replica.view(of: "p").items.count == 1)
  #expect(replica.shownPaneIds == ["p"], "the view is still shown: the next connection reads it")
}

@MainActor @Test func aPairedDevicesResetEmptiesTheViewsThatAreShown() throws {
  let (replica, _) = shown()
  _ = try replica.apply(Fixture.page(items: [Fixture.item("a", seq: 1)]))
  replica.reset()
  let view = replica.view(of: "p")
  #expect(view.items.isEmpty && view.status == .loading)
  #expect(try #require(replica.nextRead(of: "p")).afterSeq == nil)
}

@MainActor @Test func resetKeepsRefusedMessagesAndGivesUpWaitingOnes() throws {
  let replica = RenderedViewReplica(beatInterval: .seconds(60))
  let owner = RenderedViewOwner()
  for paneId in ["r", "w", "s"] {
    #expect(replica.attach(owner, paneId: paneId))
    _ = try replica.apply(Fixture.page(paneId, items: [Fixture.item("a", seq: 1)]))
  }
  #expect(replica.beginMessage("r", text: "refused"))
  replica.finishMessage("r", .refused(.stale))
  #expect(replica.beginMessage("w", text: "waiting"))
  replica.finishMessage("w", .waiting)
  #expect(replica.beginMessage("s", text: "sending"))

  replica.reset()

  #expect(replica.message(of: "r")?.state == .refused(.stale))
  #expect(replica.message(of: "w")?.state == .refused(.givenUp))
  #expect(replica.message(of: "s")?.state == .sending)
  replica.finishMessage("s", .waiting)
  #expect(replica.message(of: "s")?.state == .refused(.givenUp))
}

private func question(_ id: String = "q1", seq: UInt64 = 1) -> RenderedItem {
  var ask = Fixture.item(id, seq: seq, kind: .permission_request, text: nil)
  ask.tool = ToolCall(
    toolCallId: id, title: "ls", kind: "Bash", status: .pending, locations: [])
  ask.options = [
    PermissionOption(optionId: "1", kind: .allow_once, name: "Yes"),
    PermissionOption(optionId: "2", kind: .reject_once, name: "No"),
  ]
  return ask
}

@MainActor @Test func forgettingAPaneKeepsInFlightAnswersUntilRemoved() throws {
  let (replica, owner) = shown()
  let ask = question()
  _ = try replica.apply(Fixture.page(items: [ask]))
  #expect(replica.beginAnswer("p", itemId: "q1", optionId: "1"))
  #expect(replica.answer(to: "q1", of: "p") == .sending)

  #expect(replica.detach(owner, paneId: "p"))
  #expect(replica.answer(to: "q1", of: "p") == .sending)
  #expect(replica.attach(owner, paneId: "p"))
  _ = try replica.apply(Fixture.page(items: [ask]))
  #expect(!replica.beginAnswer("p", itemId: "q1", optionId: "2"))
  replica.finishAnswer("p", itemId: "q1", .failed)
  #expect(replica.answer(to: "q1", of: "p") == .failed)

  #expect(replica.beginAnswer("p", itemId: "q1", optionId: "2"))
  replica.finishAnswer("p", itemId: "q1", .answered)
  #expect(replica.detach(owner, paneId: "p"))
  #expect(replica.answer(to: "q1", of: "p") == nil)

  #expect(replica.attach(owner, paneId: "p"))
  _ = try replica.apply(Fixture.page(items: [ask]))
  #expect(replica.beginAnswer("p", itemId: "q1", optionId: "1"))
  replica.remove("p")
  #expect(replica.answer(to: "q1", of: "p") == nil)
}

@MainActor @Test func aViewThatStartsAgainKeepsTheAnswerOnItsWayAndNoOther() throws {
  let ask = question()
  for again in [Fixture.page(items: [ask], reset: true), Fixture.page(epoch: "e2", items: [ask])] {
    let (replica, _) = shown()
    _ = try replica.apply(Fixture.page(items: [ask]))
    #expect(replica.beginAnswer("p", itemId: "q1", optionId: "1"))
    while try replica.apply(again) == .restart {}
    #expect(replica.answer(to: "q1", of: "p") == .sending)
    #expect(!replica.beginAnswer("p", itemId: "q1", optionId: "2"))

    replica.finishAnswer("p", itemId: "q1", .answered)
    _ = try replica.apply(Fixture.page(epoch: "e3", items: [ask]))
    #expect(replica.answer(to: "q1", of: "p") == nil)
  }
}
