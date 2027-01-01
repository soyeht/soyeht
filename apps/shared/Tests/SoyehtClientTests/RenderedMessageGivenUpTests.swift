import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

private typealias Fixture = RenderedViewFixture

/// The pane `p` as the engine tells it now, changed by `change`.
@MainActor private func tell(_ client: EngineClient, _ change: (inout Pane) -> Void) throws {
  var pane = try #require(client.pane("p"))
  change(&pane)
  client.upsertPane(pane)
}

private func question() -> RenderedItem {
  var item = Fixture.item("ask", seq: 2, kind: .permission_request, text: nil)
  item.tool = ToolCall(
    toolCallId: "ask", title: "rm -rf build", kind: "Bash", status: .pending, locations: [])
  item.options = []
  return item
}

/// What becomes of a message whose view goes, moves or loses the computer: it never waits for, or
/// reaches, another one, and a wait that ends without the person says so (contract 28, section 5).
extension PhoneMessageTests {
  private var givenUp: RenderedDelivery { .refused(.givenUp) }

  private func expectGivenUp(
    _ client: EngineClient, _ engine: PhoneEngine, says: Int, _ name: String
  ) {
    #expect(client.renderedViews.message(of: "p")?.state == givenUp, "\(name)")
    #expect(client.renderedViews.message(of: "p")?.state.sentence == ClientPolicy.renderedGivenUp)
    #expect(engine.count(.paneViewSay) == says, "\(name)")
    #expect(client.drafts.text(for: "p") == "next", "\(name)")
  }

  @Test func aMessageSentAsItsViewClosesNeverWaits() async throws {
    let (engine, client, owner) = try await showing([Fixture.item("a", seq: 1)])
    engine.saying = [.harness_busy]
    engine.holding = true
    #expect(send("next", from: client))
    await settle { engine.count(.paneViewSay) == 1 }
    client.hideRenderedView("p", owner: owner)
    engine.answerSays()
    await settle { client.renderedViews.message(of: "p")?.state != .sending }
    // Opened again on a harness that waits: the text is not sent behind the person's back.
    client.showRenderedView("p", owner: owner)
    await settle { client.renderedViews.isCurrent("p") }
    await readAgain(client, engine)
    expectGivenUp(client, engine, says: 1, "hidden while sending")
    // Until the next change of the field.
    client.drafts.set("next!", for: "p")
    client.renderedDraftChanged("next!", in: "p")
    #expect(client.renderedViews.message(of: "p") == nil)
    client.hideRenderedView("p", owner: owner)
  }

  @Test func aMessageLeftWaitingIsGivenUpWithItsViewAndSaidSoWhenItIsOpenedAgain() async throws {
    for another in [false, true] {
      let (engine, client, owner) = try await waiting()
      client.hideRenderedView("p", owner: owner)
      if another { engine.epoch = "e2" }
      engine.idle = true
      client.showRenderedView("p", owner: owner)
      await settle { client.renderedViews.isCurrent("p") }
      expectGivenUp(client, engine, says: 1, "another session: \(another)")
      client.hideRenderedView("p", owner: owner)
      // The field changed while no view was up: the word goes.
      client.drafts.set("", for: "p")
      client.showRenderedView("p", owner: owner)
      #expect(client.renderedViews.message(of: "p") == nil)
      client.hideRenderedView("p", owner: owner)
    }
  }

  @Test func aWaitEndedByTheEngineOrThePaneSaysTheMessageWasNotSent() async throws {
    let ends: [(String, @MainActor (EngineClient, PhoneEngine) throws -> Void)] = [
      ("another view", { _, engine in engine.epoch = "e2" }),
      (
        "the program changed",
        { client, _ in
          try tell(client) { $0.terminalHarness = nil }
        }
      ),
      ("the program ended", { client, _ in try tell(client) { $0.state = .dead } }),
      ("the connection was lost", { client, _ in client.renderedViews.cancelInFlight() }),
    ]
    for (name, end) in ends {
      let (engine, client, owner) = try await waiting()
      try end(client, engine)
      engine.idle = true
      await readAgain(client, engine)
      await settle { client.renderedViews.message(of: "p")?.state == .refused(.givenUp) }
      expectGivenUp(client, engine, says: 1, name)
      client.hideRenderedView("p", owner: owner)
    }
  }

  @Test func aDisconnectGivesUpTheMessageThatWaitsAndTheOneOnItsWay() async throws {
    for sending in [false, true] {
      let (engine, client, owner) = try await showing([Fixture.item("a", seq: 1)])
      engine.saying = [.harness_busy]
      engine.idle = false
      engine.holding = sending
      #expect(send("next", from: client))
      await settle {
        sending
          ? engine.count(.paneViewSay) == 1
          : client.renderedViews.message(of: "p")?.state == .waiting
      }
      client.disconnect()
      engine.answerSays()
      await settle { client.renderedViews.message(of: "p")?.state == .refused(.givenUp) }
      expectGivenUp(client, engine, says: 1, "sending: \(sending)")
      client.hideRenderedView("p", owner: owner)
    }
  }

  @Test func aQuestionLeavesTheMessageWaitingAndTwoIdlePagesSendItOnce() async throws {
    let (engine, client, owner) = try await waiting()
    engine.items = [Fixture.item("a", seq: 1), question()]
    engine.idle = true
    await readAgain(client, engine)
    #expect(client.renderedViews.message(of: "p")?.state == .waiting, "the dialog takes Enter")
    #expect(engine.count(.paneViewSay) == 1)

    engine.items = [Fixture.item("a", seq: 1)]
    engine.epoch = "e1"
    var answered = question()
    answered.tool?.status = .completed
    answered.seq = "3"
    engine.items.append(answered)
    engine.holding = true
    await readAgain(client, engine)
    await readAgain(client, engine)
    await settle { engine.count(.paneViewSay) == 2 }
    engine.answerSays()
    await settle { client.renderedViews.message(of: "p") == nil }
    #expect(engine.count(.paneViewSay) == 2, "one send for two idle pages")
    client.hideRenderedView("p", owner: owner)
  }

  @Test func aViewBeingReadKeepsTheMessageWaitingAndTheFieldOpen() async throws {
    let (engine, client, owner) = try await waiting()
    _ = client.renderedViews.noteChange(
      PaneViewChangedEvent(paneId: "p", state: .live, lastSeq: "2"))
    #expect(client.renderedMessageBlock("p", message: "next") == .reading)
    #expect(client.renderedViews.message(of: "p")?.state == .waiting)
    #expect(client.renderedViews.takeWaitingMessage("p") == nil, "not before the page")
    #expect(engine.count(.paneViewSay) == 1)
    client.hideRenderedView("p", owner: owner)
  }

  /// The person opens the terminal and presses Enter on the text that was left there: the field
  /// that still holds it is emptied, so no tap types it a second time.
  @Test func aMessageSubmittedInTheTerminalAfterAllLeavesTheField() async throws {
    let withheld = PaneViewSayResult(acceptedBytes: 9, complete: false, refused: .pane_busy)
    let cut = PaneViewSayResult(acceptedBytes: 3, complete: false)
    let refusals: [(String, ErrorKind?, PaneViewSayResult?)] = [
      ("no Enter", nil, withheld), ("cut short", nil, cut), ("left", .input_left, nil),
      ("unknown", .internal_error, nil),
    ]
    for (name, refusal, answer) in refusals {
      // The same words said before are not this message.
      let before = Fixture.item("old", seq: 1, kind: .user_message, text: "next")
      let (engine, client, owner) = try await showing([before])
      if let refusal { engine.saying = [refusal] }
      if let answer { engine.said = answer }
      #expect(send("next", from: client))
      await settle { client.renderedViews.message(of: "p")?.state.mayHaveArrived == true }
      let other = Fixture.item("other", seq: 2, kind: .user_message, text: "something else")
      engine.items = [before, other]
      await readAgain(client, engine)
      #expect(client.renderedViews.message(of: "p") != nil, "another message: \(name)")
      #expect(client.drafts.text(for: "p") == "next", "\(name)")
      // In the terminal the conversation is not shown; it is read anew after.
      client.hideRenderedView("p", owner: owner)
      engine.items.append(Fixture.item("sent", seq: 3, kind: .user_message, text: "next\n"))
      client.showRenderedView("p", owner: owner)
      await settle { client.renderedViews.message(of: "p") == nil }
      #expect(client.renderedViews.message(of: "p") == nil, "\(name)")
      #expect(client.drafts.text(for: "p") == "", "\(name)")
      client.hideRenderedView("p", owner: owner)
    }
  }

  /// A message that may be in the input line, of a view that holds `items`.
  private func leftInTheLine(_ items: [RenderedItem]) async throws -> (
    PhoneEngine, EngineClient, RenderedViewOwner
  ) {
    let (engine, client, owner) = try await showing(items)
    engine.saying = [.input_left]
    #expect(send("next", from: client))
    await settle { client.renderedViews.message(of: "p")?.state == .refused(.inputLeft) }
    return (engine, client, owner)
  }

  private func typed(_ localId: String, seq: UInt64) -> RenderedItem {
    Fixture.item(localId, seq: seq, kind: .user_message, text: "next")
  }

  private func expectKept(_ client: EngineClient, _ name: String) {
    #expect(client.renderedViews.message(of: "p")?.state == .refused(.inputLeft), "\(name)")
    #expect(client.drafts.text(for: "p") == "next", "\(name)")
  }

  /// The next page shows the message: the field is emptied, the notice goes, and the view is left.
  private func expectTakenOut(
    _ client: EngineClient, _ engine: PhoneEngine, _ owner: RenderedViewOwner
  ) async {
    await readAgain(client, engine)
    #expect(client.renderedViews.message(of: "p") == nil)
    #expect(client.drafts.text(for: "p") == "")
    client.hideRenderedView("p", owner: owner)
  }

  /// The same words sent twice in a row: the record of the first one, which the view takes in
  /// while the second waits, does not stand for the second.
  @Test func aWaitingMessageIsNotTakenForTheSameWordsSaidWhileItWaited() async throws {
    let (engine, client, owner) = try await waiting()
    engine.items = [Fixture.item("a", seq: 1), typed("first", seq: 2)]
    engine.saying = [.input_left]
    engine.idle = true
    await readAgain(client, engine)
    await settle { client.renderedViews.message(of: "p")?.state == .refused(.inputLeft) }
    await readAgain(client, engine)
    expectKept(client, "the first one's record")
    engine.items.append(typed("second", seq: 3))
    await expectTakenOut(client, engine, owner)
  }

  /// The same words said long ago come back with another conversation, or with a record read
  /// again from a later place.
  @Test func anOlderMessageThatComesLaterLeavesTheFieldAsItIs() async throws {
    let views: [(String, @MainActor (PhoneEngine) -> Void)] = [
      (
        "another conversation",
        { engine in
          engine.epoch = "e2"
          engine.items = [Fixture.item("a", seq: 1), self.typed("old", seq: 2)]
        }
      ),
      ("the record without the anchor", { engine in engine.items = [self.typed("old", seq: 9)] }),
      (
        "the record numbered anew",
        { engine in
          engine.items = [self.typed("old", seq: 8), Fixture.item("a", seq: 9)]
        }
      ),
    ]
    for (name, change) in views {
      let (engine, client, owner) = try await leftInTheLine([Fixture.item("a", seq: 1)])
      // The view is read from the start, as after it was closed.
      client.hideRenderedView("p", owner: owner)
      change(engine)
      client.showRenderedView("p", owner: owner)
      await settle { client.renderedViews.isCurrent("p") }
      expectKept(client, name)
      client.hideRenderedView("p", owner: owner)
    }
  }

  @Test func theFirstMessageOfARecordLeavesTheFieldWhenItShows() async throws {
    let (engine, client, owner) = try await leftInTheLine([])
    engine.items = [typed("sent", seq: 1)]
    await expectTakenOut(client, engine, owner)
  }

  /// The field changed with no notice of it: what the person wrote is not emptied.
  @Test func aFieldWrittenSinceIsNotEmptied() async throws {
    let (engine, client, owner) = try await leftInTheLine([Fixture.item("a", seq: 1)])
    client.drafts.set("next, and then", for: "p")
    engine.items.append(typed("sent", seq: 2))
    await readAgain(client, engine)
    #expect(client.renderedViews.message(of: "p") == nil, "the notice goes")
    #expect(client.drafts.text(for: "p") == "next, and then")
    client.hideRenderedView("p", owner: owner)
  }

  @Test func stopKeepsAWaitingMessage() async throws {
    let (engine, client, owner) = try await waiting()
    let typed = recordInput(client)
    #expect(client.interruptRenderedTurn("p"))
    await settle { client.terminalInput.isIdle }
    #expect(await typed.pieces.map(\.text) == ["\u{1b}"])
    #expect(client.renderedViews.message(of: "p")?.state == .waiting)
    #expect(client.drafts.text(for: "p") == "next")
    engine.idle = true
    await readAgain(client, engine)
    await settle { client.renderedViews.message(of: "p") == nil }
    #expect(try said(engine).map(\.text) == ["next", "next"], "it goes once the harness waits")
    client.hideRenderedView("p", owner: owner)
  }

  @Test func wordsDictatedIntoTheFieldAreThePersonsEdit() async throws {
    let (engine, client, owner) = try await waiting()
    let dictated = DictationInsertion.insert("and more", into: "next", at: 4).text
    client.drafts.set(dictated, for: "p")
    client.renderedDraftChanged(dictated, in: "p")
    engine.idle = true
    await readAgain(client, engine)
    #expect(client.renderedViews.message(of: "p") == nil)
    #expect(engine.count(.paneViewSay) == 1)
    client.hideRenderedView("p", owner: owner)
  }

  @Test func aSendThatLostTheConnectionIsMadeAgainWithItsKey() async throws {
    let (engine, client, owner) = try await showing([Fixture.item("a", seq: 1)])
    engine.dropping = 1
    #expect(send("next", from: client))
    await settle { client.renderedViews.message(of: "p") == nil }
    let sent = try said(engine)
    #expect(sent.count == 2 && Set(sent.map(\.idempotencyKey)).count == 1)
    client.hideRenderedView("p", owner: owner)
  }

  @Test func aReadingRefusalClearsWhenASubsequentStopOrSendSucceeds() async throws {
    let (engine, client, owner) = try await showing([Fixture.item("a", seq: 1)])
    _ = client.renderedViews.noteChange(
      PaneViewChangedEvent(paneId: "p", state: .live, lastSeq: "2"))
    #expect(!client.interruptRenderedTurn("p"))
    #expect(client.renderedViews.refusal(of: "p") == .reading)

    await readAgain(client, engine)
    #expect(client.interruptRenderedTurn("p"))
    #expect(client.renderedViews.refusal(of: "p") == nil)

    _ = client.renderedViews.noteChange(
      PaneViewChangedEvent(paneId: "p", state: .live, lastSeq: "3"))
    #expect(!send("next", from: client))
    #expect(client.renderedViews.refusal(of: "p") == .reading)

    engine.saying = [.harness_busy]
    engine.idle = false
    await readAgain(client, engine)
    #expect(send("next", from: client))
    #expect(client.renderedViews.refusal(of: "p") == nil)
    await settle { client.renderedViews.message(of: "p")?.state == .waiting }
    #expect(client.renderedViews.refusal(of: "p") == nil)
    client.hideRenderedView("p", owner: owner)
  }
}

@Test func everyRefusalHasItsSentenceFromTheContract() {
  let cases: [(ErrorKind, RenderedDelivery, String, Bool)] = [
    (.harness_busy, .waiting, ClientPolicy.renderedWaiting, false),
    (.terminal_only, .refused(.terminalOnly), ClientPolicy.renderedTerminalOnly, true),
    (.input_left, .refused(.inputLeft), ClientPolicy.renderedInputLeft, true),
    (.pane_busy, .refused(.unread), ClientPolicy.renderedNotRead, false),
    (.stale_reference, .refused(.stale), ClientPolicy.renderedViewChanged, false),
    (.invalid_params, .refused(.invalid), ClientPolicy.renderedInvalid, true),
    (.internal_error, .refused(.unknown), ClientPolicy.renderedUnknown, true),
    (.ptyd_unavailable, .refused(.unknown), ClientPolicy.renderedUnknown, true),
    (.resync_required, .refused(.unknown), ClientPolicy.renderedUnknown, true),
    (.unknown("later"), .refused(.unknown), ClientPolicy.renderedUnknown, true),
  ]
  for (kind, delivery, sentence, terminalHelps) in cases {
    let left = RenderedDelivery(failure: ClientFailure.remote(kind.rawValue, "refused"))
    #expect(left == delivery, "\(kind)")
    #expect(left.sentence == sentence && left.terminalHelps == terminalHelps, "\(kind)")
  }
  #expect(RenderedDelivery(failure: ClientFailure.disconnected) == .refused(.unknown))
  // The two ways a message stops short of its Enter are not one.
  let withheld = RenderedDelivery(
    PaneViewSayResult(acceptedBytes: 9, complete: false, refused: .pane_busy))
  let partial = RenderedDelivery(PaneViewSayResult(acceptedBytes: 9, complete: false))
  #expect(withheld?.sentence == ClientPolicy.renderedNoEnter)
  #expect(partial?.sentence == ClientPolicy.terminalNotTakingInput)
  #expect(withheld?.terminalHelps == true && partial?.terminalHelps == true)
  #expect(RenderedDelivery(PaneViewSayResult(acceptedBytes: 9, complete: true)) == nil)
  let blocks: [(RenderedInputBlock, Bool)] = [
    (.disconnected, false), (.ended, false), (.reading, false), (.question, true),
    (.notLive, true), (.unreportedHarness, true), (.tooLong, true), (.olderEngine, true),
    (.notStarted, true), (.notTypable, true),
  ]
  for (block, terminalHelps) in blocks {
    #expect(block.terminalHelps == terminalHelps, "\(block)")
  }
  #expect(Set(blocks.map(\.0.sentence)).count == blocks.count, "each says its own")
}

@Test func aHardwareSendKeyIsDisabledWhileTheActionButtonIsStop() {
  func composer(
    sending: Bool = false, waiting: Bool = false, empty: Bool = false, running: Bool = true
  ) -> RenderedComposerState {
    RenderedComposerState(
      keys: nil, message: nil, sending: sending, waiting: waiting, draftIsEmpty: empty,
      turnRunning: running)
  }
  let waitingWhileRunning = composer(waiting: true)
  #expect(waitingWhileRunning.stops && waitingWhileRunning.enabled && !waitingWhileRunning.sends)
  let emptyWhileRunning = composer(empty: true)
  #expect(emptyWhileRunning.stops && emptyWhileRunning.enabled && !emptyWhileRunning.sends)
  let draftWhileRunning = composer()
  #expect(!draftWhileRunning.stops && draftWhileRunning.enabled && draftWhileRunning.sends)
  let sending = composer(sending: true, running: false)
  #expect(!sending.stops && !sending.enabled && !sending.sends)
}

/// The cases the engine passes (`contracts/vectors/rendered-input.json`): the client counts the
/// length of a message by what the engine types.
@Test func aMessageIsCleanedAndCountedAsTheEngineTypesIt() throws {
  let cases = ContractVector.cases(try ContractVector.load("rendered-input"), "cases")
  #expect(!cases.isEmpty)
  for item in cases {
    let name = item["name"].string ?? ""
    let text = try #require(item["text"].string)
    let typed = RenderedInput.message(text)
    #expect(typed.map { String(decoding: $0, as: UTF8.self) } == item["typed"].string, "\(name)")
    #expect(RenderedInput.isTooLong(text) == false, "\(name)")
  }
}
