import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// A move that waits with an end missing (contract 26, sections 8.3, 10.2 and 10.5): the `alone`
/// section of `contracts/vectors/move.json`, which the Windows and Linux app passes too, and what a
/// window shows of a move whose paused sheet the person closed.

private let server = MovePeer(engineId: "engine-server", name: "server")

private func word(_ action: MoveAction) -> String {
  switch action {
  case .finish: "finish"
  case .cancelMove: "cancel"
  case .force: "force"
  }
}

/// A sheet over a move to `machine`, paused at `pause`.
private func paused(_ pause: MovePause, to machine: String = "server") -> MoveSheet {
  var sheet = MoveSheet(
    paneId: "p", source: "Mac", harness: "", computers: [("engine-server", machine)], chosen: 0,
    moveId: "move-1")
  sheet.apply(.ended(index: 0, .paused(pause)))
  return sheet
}

private func pauseOf(_ found: JsonValue) -> MovePause? {
  switch found["at"].string {
  case "copying": .copying
  case "nowhere": .nowhere
  case "cannot_finish": .cannotFinish
  case "too_soon": .tooSoon
  case "cancelling": .cancelling
  case "cancelling_here": .cancellingHere(committed: found["committed"].bool ?? false)
  case "committing": .committing
  default: nil
  }
}

@Suite("A move whose other computer is not in the window")
struct MoveAloneVectorTests {
  private func alone() throws -> JsonValue { try ContractVector.load("move")["alone"] }

  @Test("the pane offers what the vector says for every state and reach")
  func offers() throws {
    let cases = ContractVector.cases(try alone(), "offers")
    #expect(cases.count >= 18)
    for found in cases {
      let ends = MoveEnds(
        answers: try #require(found["answers"].bool), reaches: try #require(found["reaches"].bool))
      let offered = MoveAction.offered(
        side: try #require(MoveSide(rawValue: found["side"].string ?? "")),
        state: try #require(MoveState(rawValue: found["state"].string ?? "")), ends: ends)
      #expect(offered.map(word) == found["offers"].array?.compactMap(\.string), "\(found)")
    }
  }

  @Test("a paused sheet offers what the vector says, and says when a refused release can be done")
  func pauses() throws {
    let cases = ContractVector.cases(try alone(), "pauses")
    #expect(cases.count >= 8)
    for found in cases {
      let sheet = paused(try #require(pauseOf(found)))
      let page = try #require(sheet.paused(MoveEnds(reaches: false), now: Date()))
      #expect(page.actions.map(word) == found["offers"].array?.compactMap(\.string), "\(found)")
    }
    for found in ContractVector.cases(try alone(), "leftOfLease") {
      let at = found["sinceCommitSec"].int.map { 10_000 - Double($0) }
      let said = MoveWords.releaseIn(at: at, now: 10_000, source: found["source"].string ?? "")
      #expect(said == found["text"].string, "\(found)")
    }
  }

  @Test("the question before a release reads as the vector's")
  func question() throws {
    let found = try alone()["question"]
    let sheet = paused(.nowhere, to: try #require(found["machine"].string))
    let ends = MoveEnds(source: try #require(found["source"].string), reaches: false)
    #expect(sheet.releaseQuestion(ends) == found["text"].string)
  }

  @Test("the carrier asks only the source")
  func everyCase() async throws {
    let scenario = try ContractVector.load("move")["carrier"]["scenario"]
    let cases = ContractVector.cases(try alone(), "cases")
    #expect(cases.count >= 10)
    for testCase in cases { await expectCase(testCase, over: scenario) }
  }

  @Test("a paused sheet says what stays open only when an end is missing, naming both computers")
  func whatStaysOpen() throws {
    func lines(_ ends: MoveEnds) -> [String]? {
      paused(.cancelling).paused(ends, now: Date())?.lines
    }
    let source = "Mac Studio"
    #expect(lines(MoveEnds(source: source))?.count == 1)
    for reaches in [true, false] {
      let silent = try #require(lines(MoveEnds(source: source, answers: false, reaches: reaches)))
      #expect(silent.count == 2 && silent[1].hasPrefix("Mac Studio is not answering."))
    }
    let gone = try #require(lines(MoveEnds(source: source, reaches: false)))
    #expect(gone.count == 2 && gone[1].contains("on server"))
    #expect(gone[1].contains("stays open on Mac Studio"))
    // Nobody can say that the other computer did not start the session.
    let nowhere = paused(.nowhere).paused(MoveEnds(source: source, reaches: false), now: Date())
    #expect(nowhere?.lines == [gone[1]])
  }
}

/// What is missing while a move waits, and what the window then does with the pane's button.
enum MissingEnd: CaseIterable, Sendable {
  case silentSource, silentTarget, removed, replaced
}

/// A window whose pane `p` holds a move to the server in `state`, over the engines of a rig.
@MainActor
private struct MovingWindow {
  let rig: MoveRig
  let client: EngineClient

  init(_ state: MoveState, missing: MissingEnd, mode: PaneMode = .agent) throws {
    let silent = missing == .silentSource ? "source" : "target"
    rig = try scriptedRig(
      """
      {"start": {"source": "\(state.rawValue)", "target": "arrived"},
       "faults": [{"on": "\(silent) move.status", "do": "disconnect", "times": 100000},
                  {"on": "\(silent) move.cancel", "do": "disconnect", "times": 100000}]}
      """)
    client = EngineClient(socket: "/tmp/move-closed-sheet.sock")
    client.connected = missing != .silentSource
    show(state, mode: mode)
    reach(["engine-server"])
  }

  /// The source's engine told that the move is in `state`.
  func show(_ state: MoveState, mode: PaneMode = .agent) {
    var pane = PaneLayoutFixture.pane("p", workspace: "w", mode: mode)
    if state != .released { pane.move = PaneMove(moveId: "move-1", state: state, peer: server) }
    client.acceptPane(pane)
    client.openMoves.apply(
      MoveUpdatedEvent(
        eventId: "9", at: "2026-12-23T10:00:00Z", moveId: "move-1", side: .source, state: state,
        paneId: "p", peer: server))
  }

  /// The other machines of the window are the engines `ids`.
  func reach(_ ids: [String]) {
    var route = MoveRoute(
      source: MoveComputer(
        engineId: "engine-laptop", name: "Mac",
        party: MoveParty(
          machine: rig.source, peer: MovePeer(engineId: "engine-laptop", name: "Mac")),
        offersMove: true),
      targets: ids.map {
        MoveComputer(
          engineId: $0, name: "server", party: MoveParty(machine: rig.target, peer: server),
          offersMove: true)
      })
    route.time = MoveClock(world: rig.world)
    client.moveRoute = { route }
  }

  var banner: MoveBanner? { MoveSheetEntry.banner(for: "p", in: client) }
  var record: MoveRecordCard? { MoveSheetEntry.record(for: "p", in: client) }
  var offered: [MoveAction] { banner?.actions ?? record?.action.map { [$0] } ?? [] }

  /// What a press on `action` of the banner or of the record opens.
  func press(_ action: MoveAction) -> MoveSheetModel? {
    if let banner { return MoveSheetEntry.reopening(banner.move, doing: action, in: client) }
    return record.flatMap { MoveSheetEntry.answering($0, in: client) }
  }

  var asked: Int { rig.world.log.withLock { $0.count } }
}

@MainActor private func untilPaused(_ model: MoveSheetModel) async throws {
  try await waitUntil { model.paused != nil }
}

@Suite("The paused sheet of a move closes, and its pane shows the move again")
@MainActor struct MoveClosedSheetTests {
  @Test(
    "for each state of the source and each missing end",
    arguments: [MoveState.preparing, .prepared, .committing, .committed], MissingEnd.allCases)
  func closesAndIsFoundAgain(state: MoveState, missing: MissingEnd) async throws {
    let window = try MovingWindow(state, missing: missing)
    let gate = MoveGate()
    window.rig.world.holds.withLock { $0["target move.status"] = gate }
    var model = window.press(
      window.record == nil && missing != .silentSource ? .finish : .cancelMove)
    if missing != .silentSource {
      // Nobody answers there: the person gives up waiting.
      await gate.untilHeld()
      model?.cancel()
      await gate.release()
    }
    try await untilPaused(try #require(model))
    switch missing {
    case .silentSource, .silentTarget: break
    case .removed: window.reach([])
    case .replaced: window.reach(["engine-other"])
    }

    let gone = missing == .removed || missing == .replaced
    let page = try #require(model?.paused)
    #expect(page.lines.last?.contains("You can close this") == (missing != .silentTarget))
    #expect(page.lines.last?.contains("stays open on Mac") == gone)
    #expect(!page.actions.isEmpty && (!gone || !page.actions.contains(.finish)))
    #expect(model?.sheet.canDismiss == true)
    let asked = window.asked
    model = nil
    await Task.yield()
    #expect(window.asked == asked, "closing sends nothing")

    // The banner or the record shows it, and each of its buttons opens the sheet on the move again.
    #expect((window.banner != nil) == (state != .committed))
    #expect((window.record != nil) == (state == .committed))
    let note = window.banner?.note ?? window.record?.note ?? ""
    #expect(note.hasPrefix("Mac is not answering.") == (missing == .silentSource))
    if gone { #expect(window.offered == [state == .committed ? .force : .cancelMove]) }
    #expect(!window.offered.isEmpty)
    for action in window.offered {
      let again = try #require(window.press(action))
      #expect(again.sheet.moveId == "move-1" && again.sheet.candidate?.name == "server")
      again.cancel()
    }

    // What the source tells after the close is on the pane, and no sheet is needed for it.
    window.show(.committed)
    #expect(window.banner == nil && window.record != nil)
    window.show(.released)
    #expect(window.banner == nil && window.record == nil)
  }

  @Test("Cancel the move stops asking a silent source after a request's time, and says so")
  func theLimitOfACancel() async throws {
    let window = try MovingWindow(.prepared, missing: .silentSource)
    let model = try #require(window.press(.cancelMove))
    try await untilPaused(model)
    #expect(window.rig.world.clock.withLock { $0 } == UInt64(ClientPolicy.requestTimeoutMs))
    #expect(sent(window.rig, "source move.cancel").isEmpty)
    let page = try #require(model.paused)
    let said = MoveWords.fill(ClientPolicy.movePausedCancellingHere, [("source", "Mac")])
    #expect(page.lines.first == said)
    #expect(page.lines.count == 2 && page.actions == [.cancelMove])
  }

  @Test(
    "a release with nobody to ask is done at the second press, and any other answer sends nothing")
  func releasing() async throws {
    let window = try MovingWindow(.committed, missing: .silentTarget)
    #expect(window.record?.action == .cancelMove && window.record?.note == nil)
    window.reach([])
    #expect(window.record?.action == .force)
    #expect(window.record?.note?.contains("on server, is not in this window") == true)
    let model = try #require(window.press(.force))
    #expect(model.releaseQuestion?.contains("starts it again on Mac") == true)
    #expect(model.sheet.canDismiss && window.asked == 0)

    // Refused because the lease runs, it says when, and asks again before the next try.
    model.decide(.force)
    #expect(model.releaseQuestion == nil)
    try await untilPaused(model)
    #expect(model.paused?.lines.first?.contains("on Mac. You can do it in 5m.") == true)
    let asked = window.asked
    model.decide(.force)
    #expect(model.releaseQuestion != nil && window.asked == asked)
    window.rig.world.clock.withLock { $0 += UInt64(ProtocolLimits.moveLeaseSec) * 1000 }
    model.decide(.force)
    try await waitUntil {
      if case .ended(.stopped) = model.sheet.stage { true } else { false }
    }
    #expect(
      sent(window.rig, "target move.cancel").isEmpty
        && sent(window.rig, "target move.status").isEmpty)
  }

  @Test("a failed forced release with peer gone offers force again instead of cancel")
  func failedForcedReleaseOffersForce() async throws {
    let window = try MovingWindow(.committed, missing: .silentSource)
    window.client.connected = true
    window.reach([])
    let model = try #require(window.press(.force))
    // Confirm the release question; source disconnects on move.cancel.
    model.decide(.force)
    try await untilPaused(model)
    let page = try #require(model.paused)
    #expect(page.actions == [.force], "expected force, got \(page.actions)")
  }

  @Test("a button drawn before the window changed does nothing the pane no longer offers")
  func aButtonThatIsLate() throws {
    let window = try MovingWindow(.prepared, missing: .silentTarget)
    let banner = try #require(window.banner)
    window.reach([])
    #expect(MoveSheetEntry.reopening(banner.move, doing: .finish, in: window.client) == nil)
    #expect(window.banner?.actions == [.cancelMove])
  }

  @Test(
    "every kind of pane that can move shows its move when selected, whether its machine answers")
  func everyKindOfPane() throws {
    var movable: [PaneMode] = []
    for mode in PaneMode.allCases {
      let window = try MovingWindow(.released, missing: .silentTarget, mode: mode)
      guard MoveSheetEntry.menu(for: "p", in: window.client) == .enabled else { continue }
      movable.append(mode)
      for state in [MoveState.preparing, .prepared, .committing, .committed] {
        window.show(state, mode: mode)
        for connected in [true, false] {
          window.client.connected = connected
          #expect((window.banner != nil) != (window.record != nil), "\(mode) \(state) \(connected)")
        }
      }
    }
    // Only an agent pane draws the record (`AgentPaneColumn`), and only it can move.
    #expect(movable == [.agent])
  }
}
