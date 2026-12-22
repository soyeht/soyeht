import Foundation
import SoyehtProtocol
import SwiftTerm
import Testing

@testable import SoyehtClient

private typealias Fixture = RenderedViewFixture

// MARK: The rows

private func question(
  _ localId: String = "ask-1", seq: UInt64 = 3, status: ToolStatus = .pending,
  truncated: Bool = false, options: [String] = ["1", "2"]
) -> RenderedItem {
  var item = Fixture.item(localId, seq: seq, kind: .permission_request, text: nil)
  item.tool = ToolCall(
    toolCallId: localId, title: "rm -rf build", kind: "Bash", status: status, locations: [])
  item.options = options.map {
    PermissionOption(optionId: $0, kind: .allow_once, name: "Key \($0)")
  }
  item.truncated = truncated ? true : nil
  return item
}

private func turnEnd(_ localId: String, seq: UInt64, reason: TurnStopReason) -> RenderedItem {
  var item = Fixture.item(localId, seq: seq, kind: .turn_end, text: nil)
  item.stopReason = reason
  return item
}

private func words(_ rows: [RenderedRow]) -> [String] {
  rows.map {
    switch $0 {
    case .message(let message, _, let truncated):
      "\(message.role.rawValue):\(message.tool?.title ?? message.text)\(truncated ? "…" : "")"
    case .question(let question): "question:\(question.line):\(question.options.count)"
    case .turnEnd(_, let note): "end:\(note)"
    }
  }
}

@MainActor @Test func aBoundPanesRowsStayInOrderWhenTheEngineStartsTheViewAgain() throws {
  let replica = RenderedViewReplica()
  _ = replica.attach(RenderedViewOwner(), paneId: "p")
  var asked = Fixture.item("u", seq: 1, kind: .user_message, text: "build it")
  asked.truncated = true
  _ = try replica.apply(
    Fixture.page(items: [
      asked, Fixture.call("make", seq: 2, status: .in_progress),
      Fixture.item("a", seq: 3, text: "Done."), turnEnd("t1", seq: 4, reason: .end_turn),
      turnEnd("t2", seq: 5, reason: .cancelled),
    ]))
  #expect(
    words(replica.view(of: "p").rows) == [
      "user:build it…", "assistant:Run make", "assistant:Done.", "end:Stopped",
    ])

  // The call ends: it comes again with a higher `seq` and stays where it was.
  _ = try replica.apply(
    Fixture.page(items: [Fixture.call("make", seq: 6, order: 2, status: .completed)]))
  let rows = replica.view(of: "p").rows
  #expect(rows.map(\.id) == ["u", "make", "a", "t2"])
  guard case .message(let call, let revision, _) = rows[1] else {
    Issue.record("not a call")
    return
  }
  #expect(call.tool?.status == .completed && revision == 6)

  // An engine that started over numbers from 1 again: nothing of the old view is left.
  _ = try replica.apply(
    Fixture.page(
      epoch: "e2",
      items: [
        Fixture.item("u2", seq: 1, kind: .user_message, text: "again"),
        Fixture.item("a2", seq: 2, text: "Again."),
      ], reset: true))
  #expect(words(replica.view(of: "p").rows) == ["user:again", "assistant:Again."])
}

@MainActor @Test func aQuestionOffersItsAnswersAndATruncatedOrEndedOneNone() {
  let waiting = RenderedQuestion(question())
  #expect(waiting?.waiting == true && waiting?.options.map(\.optionId) == ["1", "2"])
  #expect(RenderedQuestion(question(truncated: true))?.options.isEmpty == true)
  let ended = RenderedQuestion(question(status: .completed))
  #expect(ended?.waiting == false && ended?.options.isEmpty == true)

  var view = RenderedView()
  view.items = [question("ask-1", seq: 1, status: .completed), question("ask-2", seq: 2)]
  view.drawRows()
  #expect(view.waitingQuestion?.itemId == "ask-2")
}

// MARK: Which face

@MainActor @Test func aPaneShowsItsConversationWhenItHasOneUnlessThePersonChoseTheTerminal() {
  func face(
    _ status: RenderedViewStatus, items: Bool = false, terminal: Bool = false, harness: Bool = true
  ) -> PaneFace {
    PaneFacePolicy.face(
      status: status, hasItems: items, prefersTerminal: terminal, runsHarness: harness)
  }
  #expect(face(.live) == .conversation)
  #expect(face(.pending) == .conversation)
  #expect(face(.unreadable, items: true) == .conversation)
  #expect(face(.unreadable) == .terminal)
  for status in [RenderedViewStatus.unbound, .unavailable, .unknown("later")] {
    #expect(face(status) == .terminal)
  }
  #expect(face(.loading) == .loading)
  #expect(face(.loading, harness: false) == .terminal)
  #expect(face(.live, terminal: true) == .terminal)
}

@MainActor @Test func theChoiceOfTheTerminalIsKeptForItsPaneAcrossLaunches() {
  let preferences = MemoryPreferenceStore()
  let store = PaneFaceStore(preferences: preferences)
  #expect(!store.prefersTerminal("p"))
  store.setPrefersTerminal(true, for: "p")
  let relaunched = PaneFaceStore(preferences: preferences)
  #expect(relaunched.prefersTerminal("p") && !relaunched.prefersTerminal("q"))
  relaunched.setPrefersTerminal(false, for: "p")
  #expect(!PaneFaceStore(preferences: preferences).prefersTerminal("p"))
}

// MARK: The client

/// A paired device's engine: it serves one view and records what it is asked.
@MainActor private final class PhoneEngine {
  var items: [RenderedItem] = []
  var state = RenderedViewState.live
  var asked: [(method: RequestMethod, params: JsonValue)] = []
  var refusal: [RequestMethod: String] = [:]

  func serve(_ method: RequestMethod, _ params: JsonValue) async throws -> JsonValue {
    if method == .paneViewRead {
      if let kind = refusal[method] { throw ClientFailure.remote(kind, "refused") }
      return try .encoded(Fixture.page(state: state, items: items))
    }
    asked.append((method, params))
    if let kind = refusal[method] { throw ClientFailure.remote(kind, "refused") }
    return .object([:])
  }

  func count(_ method: RequestMethod) -> Int { asked.filter { $0.method == method }.count }
}

@MainActor private func phone(_ engine: PhoneEngine) throws -> EngineClient {
  let client = EngineClient(
    credential: DeviceCredential(
      engineId: "engine", deviceId: "phone",
      address: try #require(URL(string: "ws://100.64.0.1:8291")),
      token: "token", key: Data(repeating: 0, count: 32), engineKey: Data(repeating: 1, count: 32)))
  client.requestStub = { method, params in try await engine.serve(method, params) }
  client.connected = true
  client.connectionActor = Actor(role: .human_device, client: "iphone", deviceId: "phone")
  client.renderedViews.beatInterval = .seconds(3600)
  client.paneSizes.settleDelay = .zero
  client.upsertPane(pane())
  return client
}

/// The terminal pane `p` with the harness `foreground` in its foreground; a shell's when `nil`.
private func pane(_ foreground: String? = "registry.claude-acp") -> Pane {
  var pane = PaneLayoutFixture.pane("p", workspace: "w", mode: .terminal)
  pane.terminalHarness = foreground.map { TerminalHarness(id: $0, name: $0) }
  return pane
}

/// A phone whose view of `p` holds `items`.
@MainActor private func showing(_ items: [RenderedItem]) async throws -> (
  PhoneEngine, EngineClient, RenderedViewOwner
) {
  let engine = PhoneEngine()
  engine.items = items
  let client = try phone(engine)
  let owner = RenderedViewOwner()
  client.showRenderedView("p", owner: owner)
  await settle { client.renderedViews.isCurrent("p") }
  return (engine, client, owner)
}

@MainActor @Test func aQuestionIsAnsweredExactlyOnce() async throws {
  let (engine, client, owner) = try await showing([question()])
  #expect(!client.answerRenderedQuestion("p", itemId: "ask-1", optionId: "9"), "not offered")
  #expect(client.answerRenderedQuestion("p", itemId: "ask-1", optionId: "1"))
  #expect(!client.answerRenderedQuestion("p", itemId: "ask-1", optionId: "2"), "on its way")
  await settle { client.renderedViews.answer(to: "ask-1", of: "p") == .answered }
  #expect(!client.answerRenderedQuestion("p", itemId: "ask-1", optionId: "1"))

  #expect(engine.count(.paneViewAnswer) == 1)
  let sent = try engine.asked.first?.params.decoded(PaneViewAnswerParams.self)
  #expect(sent?.paneId == "p" && sent?.itemId == "ask-1" && sent?.optionId == "1")
  client.hideRenderedView("p", owner: owner)
}

@MainActor @Test func aTruncatedQuestionIsNeverAnsweredFromThePhone() async throws {
  let (engine, client, owner) = try await showing([question(truncated: true)])
  #expect(!client.answerRenderedQuestion("p", itemId: "ask-1", optionId: "1"))
  #expect(engine.asked.isEmpty)
  client.hideRenderedView("p", owner: owner)
}

@MainActor @Test func aRefusedAnswerEndsTheQuestionAndAFailedOneMayBeSentAgain() async throws {
  for (kind, outcome, again) in [
    (ErrorKind.stale_reference, RenderedAnswer.over, false),
    (ErrorKind.internal_error, RenderedAnswer.failed, true),
  ] {
    let (engine, client, owner) = try await showing([question()])
    engine.refusal[.paneViewAnswer] = kind.rawValue
    #expect(client.answerRenderedQuestion("p", itemId: "ask-1", optionId: "1"))
    await settle { client.renderedViews.answer(to: "ask-1", of: "p") == outcome }
    #expect(client.renderedViews.answer(to: "ask-1", of: "p") == outcome)
    #expect(client.answerRenderedQuestion("p", itemId: "ask-1", optionId: "1") == again)
    #expect(client.problem == nil, "the card says it, not an alert")
    client.hideRenderedView("p", owner: owner)
  }
}

@MainActor @Test func anAnswerDoesNotCarryOverToTheSameNameInANewView() throws {
  let replica = RenderedViewReplica()
  _ = replica.attach(RenderedViewOwner(), paneId: "p")
  _ = try replica.apply(Fixture.page(items: [question(seq: 1)]))
  #expect(replica.beginAnswer("p", itemId: "ask-1", optionId: "1"))
  replica.finishAnswer("p", itemId: "ask-1", .answered)
  _ = try replica.apply(Fixture.page(epoch: "e2", items: [question(seq: 1)], reset: true))
  #expect(replica.beginAnswer("p", itemId: "ask-1", optionId: "1"))
}

// MARK: Typing

/// The pieces a client's terminal input queue was asked to send.
private actor Typed {
  private(set) var pieces: [(paneId: String, text: String)] = []
  func take(_ paneId: String, _ data: Data) -> Int {
    pieces.append((paneId, String(decoding: data, as: UTF8.self)))
    return data.count
  }
}

@MainActor private func recordInput(_ client: EngineClient) -> Typed {
  let typed = Typed()
  client.terminalInput = TerminalInputQueue(
    send: { paneId, data in await typed.take(paneId, data) }, failed: { _ in })
  return typed
}

@MainActor @Test func aMessageFromTheConversationIsPastedAndEnteredIntoThePane() async throws {
  let (_, client, owner) = try await showing([Fixture.item("a", seq: 1)])
  let typed = recordInput(client)
  #expect(!client.sendRenderedMessage(" \n ", to: "p"))
  #expect(client.sendRenderedMessage("fix \u{1b}[201~this\r\nand that\u{3}", to: "p"))
  await settle { client.terminalInput.isIdle }
  #expect(client.interruptRenderedTurn("p"))
  await settle { client.terminalInput.isIdle }

  let pieces = await typed.pieces
  #expect(pieces.map(\.paneId) == ["p", "p"])
  #expect(
    pieces.map(\.text) == ["\u{1b}[200~fix [201~this\nand that\u{1b}[201~\r", "\u{1b}"],
    "no control character of the text ends the paste or presses a key")
  client.hideRenderedView("p", owner: owner)
}

/// What blocks a message, with nothing typed for it: `client` is asked to send and to stop.
@MainActor private func refused(_ client: EngineClient) async -> RenderedInputBlock? {
  let typed = recordInput(client)
  #expect(!client.sendRenderedMessage("hi", to: "p"))
  #expect(!client.interruptRenderedTurn("p"))
  await settle { client.terminalInput.isIdle }
  #expect(await typed.pieces.isEmpty)
  return client.renderedInputBlock("p")
}

@MainActor @Test func aMessageIsTypedOnlyWhenNoDialogCanBeOnTheTerminal() async throws {
  let (engine, client, owner) = try await showing([Fixture.item("a", seq: 1)])
  #expect(client.renderedInputBlock("p") == nil)

  // The engine tells a change: until it is read it may be a question.
  _ = client.renderedViews.noteChange(
    PaneViewChangedEvent(paneId: "p", state: .live, lastSeq: "2"))
  #expect(await refused(client) == .reading)

  // A shell in the foreground (the harness exited), and a harness whose dialogs are not reported.
  for foreground in [nil, "registry.gemini"] {
    client.upsertPane(pane(foreground))
    #expect(await refused(client) == .unreportedHarness)
  }
  client.upsertPane(pane())

  // A read that fails leaves a view that may miss a question.
  engine.refusal[.paneViewRead] = ErrorKind.internal_error.rawValue
  client.resumeRenderedViews()
  await settle { client.renderedViews.view(of: "p").readFailed }
  #expect(await refused(client) == .notLive)
  client.hideRenderedView("p", owner: owner)
  #expect(await refused(client) == .notLive, "a view nobody shows says nothing")
}

@MainActor @Test func aSessionThatIsNotLiveTakesNoMessage() async throws {
  // Before its first record a harness may be asking to trust the folder or to sign in.
  for state in [RenderedViewState.pending, .unreadable, .unbound] {
    let engine = PhoneEngine()
    engine.state = state
    let client = try phone(engine)
    let owner = RenderedViewOwner()
    client.showRenderedView("p", owner: owner)
    await settle { client.renderedViews.isCurrent("p") }
    #expect(await refused(client) == .notLive, "\(state)")
    client.hideRenderedView("p", owner: owner)
  }
}

@MainActor @Test func aMessageLongerThanOneInputPieceIsRefusedWhole() async throws {
  let (_, client, owner) = try await showing([Fixture.item("a", seq: 1)])
  let typed = recordInput(client)
  let long = String(repeating: "x", count: ClientPolicy.terminalInputChunkBytes)
  #expect(client.renderedInputBlock("p", message: long) == .tooLong)
  #expect(!client.sendRenderedMessage(long, to: "p"))
  await settle { client.terminalInput.isIdle }
  #expect(await typed.pieces.isEmpty)
  client.hideRenderedView("p", owner: owner)
}

@MainActor @Test func nothingIsTypedOverAQuestionOrIntoAPaneThatEnded() async throws {
  let (_, client, owner) = try await showing([question()])
  #expect(await refused(client) == .question, "the dialog would take it as its answer")
  var ended = pane()
  ended.state = .dead
  client.upsertPane(ended)
  #expect(await refused(client) == .ended)
  client.connected = false
  #expect(await refused(client) == .disconnected)
  client.hideRenderedView("p", owner: owner)
}

@MainActor @Test func keysOfTheRawTerminalReachThePaneToo() async throws {
  let engine = PhoneEngine()
  let client = try phone(engine)
  let typed = recordInput(client)
  client.select("p")
  let host = TerminalHost(client: client, paneId: "p", acceptsInput: true)
  host.updateSizeClaim("p")
  host.send(source: TerminalView(frame: .zero), data: ArraySlice("ls\r".utf8))
  await settle { client.terminalInput.isIdle }
  let pieces = await typed.pieces
  #expect(pieces.map(\.text) == ["ls\r"] && pieces.map(\.paneId) == ["p"])
}

// MARK: The size

private func grid(_ cols: Int, _ rows: Int) -> TerminalGrid { TerminalGrid(cols: cols, rows: rows) }

@MainActor private func claimed(_ engine: PhoneEngine) -> [TerminalGrid] {
  engine.asked.filter { $0.method == .paneSizeClaim }.compactMap {
    (try? $0.params.decoded(PaneSizeClaimParams.self)).map { grid(Int($0.cols), Int($0.rows)) }
  }
}

/// The pane as the engine tells it: held by `device`, or by nobody.
@MainActor private func tell(_ client: EngineClient, heldBy device: String?) {
  var told = pane()
  told.sizedBy = device.map {
    PaneSizedBy(deviceId: $0, name: $0, since: "2026-12-21T00:00:00Z", cols: 80, rows: 24)
  }
  client.upsertPane(told)
}

@MainActor @Test func switchingBetweenTheFacesClaimsAndGivesBackThePanesSize() async throws {
  let engine = PhoneEngine()
  let client = try phone(engine)
  let terminal = RenderedViewOwner()
  let sizes = client.paneSizes

  // The conversation is on screen: nothing asks for a size.
  sizes.report("p", grid: grid(48, 30))
  await settle { sizes.isIdle }
  #expect(engine.asked.isEmpty)

  sizes.hold("p", owner: terminal)
  await settle { sizes.isIdle }
  #expect(claimed(engine) == [grid(48, 30)])
  tell(client, heldBy: "phone")
  // A rotation is the same device asking for another size.
  sizes.report("p", grid: grid(100, 2000))
  await settle { sizes.isIdle }
  #expect(claimed(engine).last == grid(100, ProtocolLimits.paneMaxCells))

  sizes.letGo("p", owner: terminal)
  await settle { sizes.isIdle }
  #expect(engine.asked.map(\.method) == [.paneSizeClaim, .paneSizeClaim, .paneSizeRelease])
  tell(client, heldBy: nil)

  // Back to the terminal: the same screen's size is asked again, and given back again.
  sizes.hold("p", owner: terminal)
  await settle { sizes.isIdle }
  sizes.letGo("p", owner: terminal)
  await settle { sizes.isIdle }
  #expect(
    engine.asked.map(\.method).suffix(2) == [.paneSizeClaim, .paneSizeRelease])
  // The engine restores the computer's size by itself; the phone never resizes it.
  #expect(engine.count(.paneResize) == 0)
}

@MainActor @Test func aViewReplacedByAnotherKeepsTheSizeAndALeftScreenGivesItBack() async throws {
  let engine = PhoneEngine()
  let client = try phone(engine)
  let (old, new) = (RenderedViewOwner(), RenderedViewOwner())
  let sizes = client.paneSizes
  sizes.report("p", grid: grid(48, 30))
  sizes.hold("p", owner: old)
  sizes.hold("p", owner: new)
  await settle { sizes.isIdle }
  sizes.letGo("p", owner: old)
  await settle { sizes.isIdle }
  #expect(engine.asked.map(\.method) == [.paneSizeClaim])
  // Leaving at once, before the claim went: nothing is left claimed.
  sizes.letGo("p", owner: new)
  sizes.hold("p", owner: new)
  sizes.letGo("p", owner: new)
  await settle { sizes.isIdle }
  #expect(engine.asked.map(\.method) == [.paneSizeClaim, .paneSizeRelease])
}

@MainActor @Test func aSizeTheComputerTookBackIsClaimedAgainOnlyWhenTyping() async throws {
  let engine = PhoneEngine()
  let client = try phone(engine)
  let terminal = RenderedViewOwner()
  let sizes = client.paneSizes
  sizes.report("p", grid: grid(48, 30))
  sizes.hold("p", owner: terminal)
  await settle { sizes.isIdle }
  tell(client, heldBy: "phone")
  sizes.used("p")
  tell(client, heldBy: nil)
  await settle { sizes.isIdle }
  #expect(claimed(engine).count == 1, "the computer is not fought")

  sizes.used("p")
  await settle { sizes.isIdle }
  #expect(claimed(engine) == [grid(48, 30), grid(48, 30)])
}

@MainActor @Test func aSizeAnotherDeviceHoldsIsNeitherTakenNorGivenBack() async throws {
  let engine = PhoneEngine()
  engine.refusal[.paneSizeClaim] = ErrorKind.pane_busy.rawValue
  let client = try phone(engine)
  let terminal = RenderedViewOwner()
  let sizes = client.paneSizes
  tell(client, heldBy: "tablet")
  sizes.report("p", grid: grid(48, 30))
  sizes.hold("p", owner: terminal)
  await settle { sizes.isIdle }
  #expect(sizes.busy == ["p"])
  sizes.letGo("p", owner: terminal)
  await settle { sizes.isIdle }
  #expect(engine.count(.paneSizeRelease) == 0)
  // The other device lets go: the pane is no longer busy, and is not asked for by itself.
  tell(client, heldBy: nil)
  #expect(sizes.busy.isEmpty)
  #expect(engine.count(.paneSizeClaim) == 1)
  tell(client, heldBy: "tablet")

  // A claim that was accepted and then taken over by another device is not released either.
  engine.refusal = [:]
  sizes.hold("p", owner: terminal)
  await settle { sizes.isIdle }
  sizes.letGo("p", owner: terminal)
  await settle { sizes.isIdle }
  #expect(engine.count(.paneSizeRelease) == 0)
}

@MainActor @Test func aConnectionThatEndedTookTheClaimAndTheNextOneAsksAgain() async throws {
  let engine = PhoneEngine()
  let client = try phone(engine)
  let sizes = client.paneSizes
  let terminal = RenderedViewOwner()
  sizes.report("p", grid: grid(48, 30))
  sizes.hold("p", owner: terminal)
  await settle { sizes.isIdle }
  client.connected = false
  sizes.cancelInFlight()
  sizes.used("p")
  #expect(sizes.isIdle)
  client.connected = true
  sizes.resume()
  await settle { sizes.isIdle }
  #expect(engine.asked.map(\.method) == [.paneSizeClaim, .paneSizeClaim])
}

@MainActor @Test func aReleaseThatFailedIsAskedAgainUntilItGoesThrough() async throws {
  let engine = PhoneEngine()
  let client = try phone(engine)
  let terminal = RenderedViewOwner()
  let sizes = client.paneSizes
  sizes.releaseRetryDelay = .milliseconds(5)
  sizes.report("p", grid: grid(48, 30))
  sizes.hold("p", owner: terminal)
  await settle { sizes.isIdle }
  engine.refusal[.paneSizeRelease] = ErrorKind.internal_error.rawValue
  sizes.letGo("p", owner: terminal)
  await settle { engine.count(.paneSizeRelease) >= 2 }
  #expect(engine.count(.paneSizeRelease) >= 2)
  engine.refusal = [:]
  let failed = engine.count(.paneSizeRelease)
  await settle { engine.count(.paneSizeRelease) > failed }
  await settle { sizes.isIdle }
  let asked = engine.count(.paneSizeRelease)
  try await Task.sleep(for: .milliseconds(80))
  #expect(engine.count(.paneSizeRelease) == asked, "once it went through it is not asked again")

  // A view that comes back after a release that failed claims its size again.
  engine.refusal[.paneSizeRelease] = ErrorKind.internal_error.rawValue
  sizes.releaseRetryDelay = .seconds(3600)
  sizes.hold("p", owner: terminal)
  await settle { sizes.isIdle }
  sizes.letGo("p", owner: terminal)
  await settle { sizes.isIdle }
  let claims = engine.count(.paneSizeClaim)
  sizes.hold("p", owner: terminal)
  await settle { sizes.isIdle }
  #expect(engine.count(.paneSizeClaim) == claims + 1)
}
