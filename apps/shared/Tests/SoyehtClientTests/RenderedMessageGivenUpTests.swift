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
    #expect(AgentPromptDrafts.shared.text(for: "p") == "next", "\(name)")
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
    AgentPromptDrafts.shared.set("next!", for: "p")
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
      AgentPromptDrafts.shared.set("", for: "p")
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
    let refusals: [(String, ErrorKind?)] = [
      ("no Enter", nil), ("left", .input_left), ("unknown", .internal_error),
    ]
    for (name, refusal) in refusals {
      // The same words said before are not this message.
      let before = Fixture.item("old", seq: 1, kind: .user_message, text: "next")
      let (engine, client, owner) = try await showing([before])
      if let refusal { engine.saying = [refusal] } else { engine.said = withheld }
      #expect(send("next", from: client))
      await settle { client.renderedViews.message(of: "p")?.state.mayHaveArrived == true }
      let other = Fixture.item("other", seq: 2, kind: .user_message, text: "something else")
      engine.items = [before, other]
      await readAgain(client, engine)
      #expect(client.renderedViews.message(of: "p") != nil, "another message: \(name)")
      #expect(AgentPromptDrafts.shared.text(for: "p") == "next", "\(name)")
      // In the terminal the conversation is not shown; it is read anew after.
      client.hideRenderedView("p", owner: owner)
      engine.items.append(Fixture.item("sent", seq: 3, kind: .user_message, text: "next\n"))
      client.showRenderedView("p", owner: owner)
      await settle { client.renderedViews.message(of: "p") == nil }
      #expect(client.renderedViews.message(of: "p") == nil, "\(name)")
      #expect(AgentPromptDrafts.shared.text(for: "p") == "", "\(name)")
      client.hideRenderedView("p", owner: owner)
    }
  }

  @Test func wordsDictatedIntoTheFieldAreThePersonsEdit() async throws {
    let (engine, client, owner) = try await waiting()
    let dictated = DictationInsertion.insert("and more", into: "next", at: 4).text
    AgentPromptDrafts.shared.set(dictated, for: "p")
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
