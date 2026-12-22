import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// The banner of "A move to {machine} didn't finish." (contract 26, section 10.5): which moves wait
/// for the person and which one a window can finish. The cases of `state/moves/tests.rs` of the
/// Windows and Linux app.

private let linuxBox = MovePeer(engineId: "e2", name: "Linux box")

private func info(
  _ id: String, _ side: MoveSide, _ state: MoveState, pane: String? = "p",
  peer: MovePeer? = linuxBox
) -> MoveInfo {
  MoveInfo(moveId: id, side: side, state: state, paneId: pane, peer: peer)
}

private func updated(
  _ id: String, _ state: MoveState, side: MoveSide = .source, pane: String? = "p",
  continuation: MoveContinuation? = nil, warnings: [MoveWarning]? = nil
) -> MoveUpdatedEvent {
  MoveUpdatedEvent(
    eventId: "9", at: "2026-12-17T10:00:00Z", moveId: id, side: side, state: state, paneId: pane,
    peer: linuxBox, warnings: warnings, continuation: continuation)
}

private func held(_ infos: [MoveInfo]) -> MoveOpenMoves {
  var moves = MoveOpenMoves()
  do {
    try moves.load(snapshot(infos))
  } catch {
    Issue.record("\(error)")
  }
  return moves
}

private func snapshot(_ infos: [MoveInfo]) throws -> [String: [JsonValue]] {
  [SnapshotSection.moves.rawValue: try infos.map { try JsonValue.encoded($0) }]
}

/// The route of a window that reaches the Linux box and is itself the Mac.
private func route(_ rig: MoveRig) -> @MainActor () -> MoveRoute? {
  {
    MoveRoute(
      source: MoveParty(machine: rig.source, peer: MovePeer(engineId: "e1", name: "Mac")),
      targets: [
        MoveComputer(
          engineId: "e2", name: "Linux box",
          party: MoveParty(machine: rig.target, peer: linuxBox))
      ])
  }
}

@MainActor private func expectMoving(_ model: MoveSheetModel) {
  guard case .moving = model.sheet.stage else {
    Issue.record("\(model.sheet.stage)")
    return
  }
}

@Suite("The banner of a move that did not finish")
struct MoveOpenMovesTests {
  @Test("a committed source is a record and not an unfinished move")
  func committedSource() {
    #expect(held([info("m1", .source, .committed)]).unfinished().isEmpty)
  }

  @Test("a move that waits is unfinished, with its words, until it is final")
  func untilFinal() {
    var moves = held([info("m2", .source, .prepared)])
    let waiting = moves.unfinished()
    #expect(waiting.count == 1)
    #expect(waiting[0].text == "A move to Linux box didn't finish.")
    #expect(waiting[0].paneId == "p")
    moves.apply(updated("m2", .released))
    #expect(moves.unfinished().isEmpty)
  }

  @Test("an event changes a move and a final one is let go of")
  func events() {
    var moves = MoveOpenMoves()
    moves.apply(updated("m5", .preparing))
    #expect(moves.unfinished().map(\.moveId) == ["m5"])
    moves.apply(updated("m5", .prepared))
    #expect(moves.unfinished().count == 1, "the move is held once")
    moves.apply(updated("m5", .committed))
    #expect(moves.unfinished().isEmpty, "a committed source is a record")
    moves.apply(updated("m6", .arrived, side: .target))
    moves.apply(updated("m6", .started, side: .target))
    #expect(moves.unfinished().isEmpty, "a started arrival is final")
  }

  @Test("an unfinished move names the computer it goes to, on both sides")
  func bothSides() throws {
    let cases = try ContractVector.load("move")["unfinished"].array ?? []
    #expect(cases.count >= 3)
    for found in cases {
      let side = try #require(MoveSide(rawValue: found["side"].string ?? ""))
      let state = try #require(MoveState(rawValue: found["state"].string ?? ""))
      let peer = MovePeer(engineId: "e2", name: try #require(found["peer"].string))
      let moves = held([info("m3", side, state, peer: peer)])
      let told = moves.unfinished(here: found["here"].string ?? ClientPolicy.moveThisComputer)
      #expect(told.map(\.text) == [found["text"].string])
    }
  }

  @Test("the snapshot replaces what was held")
  func theSnapshotReplaces() throws {
    var moves = held([info("a", .source, .prepared)])
    try moves.load(snapshot([info("b", .source, .preparing)]))
    #expect(moves.unfinished().map(\.moveId) == ["b"])
  }

  @Test("a window finishes only a source's move whose other end it reaches")
  func otherEnd() {
    let source = held([info("m", .source, .prepared)]).unfinished()[0]
    #expect(source.otherEnd(among: ["e1", "e2", "e3"]) == 1)
    #expect(source.otherEnd(among: ["e1", "e3"]) == nil)
    let target = held([info("t", .target, .arrived)]).unfinished()[0]
    #expect(target.otherEnd(among: ["e2"]) == nil, "the carrier starts from the source's end")
    let nameless = held([info("n", .source, .prepared, peer: nil)]).unfinished()[0]
    #expect(nameless.otherEnd(among: ["e2"]) == nil)
  }

  @Test("the banner of a pane prefers the move it can finish, and tells another without buttons")
  func bannerOfAPane() {
    let moves = held([
      info("other", .source, .prepared, pane: "q"),
      info("here", .source, .prepared, pane: "p"),
      info("theirs", .target, .arrived, pane: "r"),
    ])
    let finishable = moves.banner(of: "p", reaching: ["e2"], here: "Mac")
    #expect(finishable?.move.moveId == "here" && finishable?.canFinish == true)
    let unreachable = moves.banner(of: "p", reaching: ["e9"], here: "Mac")
    #expect(unreachable?.move.moveId == "here" && unreachable?.canFinish == false)
    #expect(
      moves.banner(of: "r", reaching: ["e2"], here: "Mac")?.canFinish == false, "the target's end")
    #expect(moves.banner(of: "none", reaching: ["e2"], here: "Mac") == nil)
    #expect(moves.finishable("here", reaching: ["e2"]) && !moves.finishable("here", reaching: []))
    var committing = held([info("c", .source, .committing, pane: "c")])
    #expect(
      committing.banner(of: "c", reaching: ["e2"], here: "Mac")?.canFinish == true,
      "the banner shows it")
    #expect(!committing.finishable("c", reaching: ["e2"]), "it resolves to a record on its own")
    committing.apply(updated("c", .prepared, pane: "c"))
    #expect(committing.finishable("c", reaching: ["e2"]))
    #expect(!moves.finishable("theirs", reaching: ["e2"]))
  }

  @Test("the client holds the moves of its snapshot and of the events that follow")
  @MainActor func theClient() throws {
    let client = EngineClient(socket: "/tmp/move-open-moves.sock")
    try client.openMoves.load(snapshot([info("m1", .source, .prepared)]))
    #expect(client.openMoves.unfinished().map(\.moveId) == ["m1"])
    client.openMoves.accept(.moveUpdated, try JsonValue.encoded(updated("m1", .released)))
    #expect(client.openMoves.unfinished().isEmpty)
    try client.openMoves.load([:])
    #expect(client.openMoves.unfinished().isEmpty)
  }

  @Test("the entry offers the banner of the focused pane and reopens the sheet on that move")
  @MainActor func theEntry() throws {
    let rig = try scriptedRig("{\"start\": {\"source\": \"prepared\", \"target\": \"arrived\"}}")
    let client = EngineClient(socket: "/tmp/move-banner-entry.sock")
    client.connected = true
    client.acceptPane(PaneLayoutFixture.pane("p", workspace: "w", mode: .agent))
    client.moveRoute = route(rig)
    try client.openMoves.load(snapshot([info("m1", .source, .prepared)]))
    let banner = try #require(MoveSheetEntry.banner(for: "p", in: client))
    #expect(banner.move.moveId == "m1" && banner.canFinish)
    #expect(MoveSheetEntry.banner(for: "other", in: client) == nil)
    client.connected = false
    #expect(MoveSheetEntry.banner(for: "p", in: client) == nil)
    let model = try #require(MoveSheetEntry.reopening(banner.move, doing: .cancelMove, in: client))
    #expect(model.sheet.moveId == "m1" && model.sheet.chosen == 0)
    expectMoving(model)
    client.moveRoute = { nil }
    client.connected = true
    let told = try #require(MoveSheetEntry.banner(for: "p", in: client))
    #expect(!told.canFinish, "no computer is reachable: the move is told and not offered")
    #expect(MoveSheetEntry.reopening(banner.move, doing: .finish, in: client) == nil)
    // An arrival names this computer, also in an app that does not know its computers yet.
    try client.openMoves.load(snapshot([info("m2", .target, .arrived)]))
    #expect(
      MoveSheetEntry.banner(for: "p", in: client)?.move.text
        == "A move to this computer didn't finish.")
  }

  /// A pane whose session moved: the move it holds, and the time the pane carries for it.
  private func movedPane(
    _ state: MoveState = .committed, at: String? = nil, id: String = "m1"
  ) -> Pane {
    var pane = PaneLayoutFixture.pane("p", workspace: "w", mode: .agent)
    pane.move = PaneMove(moveId: id, state: state, peer: linuxBox, at: at)
    return pane
  }

  @Test("a pane whose move committed is a record, with the time this window saw it commit")
  func theRecord() throws {
    var moves = MoveOpenMoves()
    let now = try #require(UsageTimestamp.date(from: "2026-12-17T10:05:00Z"))
    // The window did not see the commit, so it has no time to say.
    #expect(moves.record(of: movedPane(), now: now)?.text == "Moved to Linux box.")
    moves.apply(updated("m1", .committed))
    let record = try #require(moves.record(of: movedPane(), now: now))
    #expect(record.text == "Moved to Linux box, 5m ago")
    #expect(record.peer.engineId == "e2" && record.moveId == "m1" && record.paneId == "p")
    #expect(moves.unfinished().isEmpty, "a committed source is a record, not an unfinished move")
  }

  @Test("the time the pane carries says when the window did not see the commit")
  func theRecordOfAPaneThatCarriesItsTime() throws {
    let moves = MoveOpenMoves()
    let now = try #require(UsageTimestamp.date(from: "2026-12-17T11:30:00Z"))
    let pane = movedPane(at: "2026-12-17T10:00:00Z")
    #expect(moves.record(of: pane, now: now)?.text == "Moved to Linux box, 1h 30m ago")
    let soon = try #require(UsageTimestamp.date(from: "2026-12-17T10:00:20Z"))
    #expect(moves.record(of: pane, now: soon)?.text == "Moved to Linux box, just now")
  }

  @Test("a pane in any other move, or in none, is no record")
  func notARecord() throws {
    let moves = MoveOpenMoves()
    for state in [MoveState.preparing, .prepared, .committing, .released, .started, .cancelled] {
      #expect(moves.record(of: movedPane(state), now: Date()) == nil, "\(state)")
      #expect(!MoveRecord.isOf(movedPane(state)))
    }
    #expect(
      moves.record(of: PaneLayoutFixture.pane("p", workspace: "w", mode: .agent), now: Date())
        == nil)
    #expect(MoveRecord.isOf(movedPane()))
  }

  @Test("the events keep a bounded list of notes, the newest of each move")
  func timesAreBounded() {
    var moves = MoveOpenMoves()
    for index in 0..<(MoveOpenMoves.heldNotes + 5) { moves.apply(updated("m\(index)", .prepared)) }
    #expect(moves.notes.count == MoveOpenMoves.heldNotes)
    moves.apply(updated("m40", .committed))
    #expect(moves.notes.filter { $0.moveId == "m40" }.count == 1)
    #expect(moves.notes.last?.moveId == "m40")
  }

  @Test("the card of a record offers Bring it back only for a computer the window reaches")
  @MainActor func theCard() throws {
    let rig = try scriptedRig("{\"start\": {\"source\": \"committed\", \"target\": \"arrived\"}}")
    let client = EngineClient(socket: "/tmp/move-record-card.sock")
    client.connected = true
    client.acceptPane(movedPane())
    #expect(MoveSheetEntry.record(for: "p", in: client)?.canBringBack == false)
    let card = try #require(MoveSheetEntry.record(for: "p", in: client))
    #expect(card.bringBackReason?.contains("Linux box") == true)
    #expect(card.openThereReason.contains("Linux box"))
    client.moveRoute = route(rig)
    let reachable = try #require(MoveSheetEntry.record(for: "p", in: client))
    #expect(reachable.canBringBack && reachable.bringBackReason == nil)
    client.connected = false
    #expect(MoveSheetEntry.record(for: "p", in: client)?.canBringBack == false)
    #expect(MoveSheetEntry.record(for: "none", in: client) == nil)
    let model = try #require(MoveSheetEntry.bringingBack(reachable.record, in: client))
    #expect(model.sheet.moveId == "m1" && model.sheet.chosen == 0)
    expectMoving(model)
  }

  @Test("an arrival says where from, how it continued and what the target warned of")
  func theArrival() throws {
    var moves = MoveOpenMoves()
    let now = try #require(UsageTimestamp.date(from: "2026-12-17T10:05:00Z"))
    // The engine clears the pane's move when the agent starts: the events are what the arrival is.
    moves.apply(
      updated(
        "m1", .arrived, side: .target, warnings: [MoveWarning(kind: .model_not_offered)]))
    #expect(
      moves.arrival(of: "p", here: "Mac Studio", now: now) == nil, "it has not started yet")
    moves.apply(updated("m1", .started, side: .target, continuation: .package))
    let arrival = try #require(moves.arrival(of: "p", here: "Mac Studio", now: now))
    #expect(arrival.marker == "Moved here from Linux box, 5m ago")
    #expect(arrival.peer.engineId == "e2" && arrival.moveId == "m1" && arrival.paneId == "p")
    #expect(
      arrival.lines == [
        "The last 6 messages are handed over",
        "Mac Studio doesn't offer the model this session used, so the agent uses its own default.",
      ], "the warnings of `arrived` are kept by `started`")
    #expect(moves.unfinished().isEmpty, "a started arrival is final")
    #expect(moves.arrival(of: "other", here: "Mac", now: now) == nil)
    moves.apply(
      updated(
        "m1", .started, side: .target, continuation: .native,
        warnings: [MoveWarning(kind: .unknown("later"))]))
    #expect(
      moves.arrival(of: "p", here: "Mac Studio", now: now)?.lines == [
        "The conversation continues with its own memory"
      ])
  }

  @Test("a move that did not start on this side is no arrival")
  func notAnArrival() {
    var moves = MoveOpenMoves()
    for state in [MoveState.preparing, .prepared, .committing, .committed, .released] {
      moves.apply(updated("s", state, side: .source))
    }
    moves.apply(updated("t", .started, side: .source, pane: "q"))
    moves.apply(updated("u", .arrived, side: .target, pane: "r"))
    for pane in ["p", "q", "r"] {
      #expect(moves.arrival(of: pane, here: "Mac", now: Date()) == nil)
    }
  }

  @Test("the entry offers the arrival of a pane, naming this computer as its route does")
  @MainActor func theArrivalEntry() throws {
    let rig = try scriptedRig("{\"start\": {\"source\": \"committed\", \"target\": \"arrived\"}}")
    let client = EngineClient(socket: "/tmp/move-arrival-entry.sock")
    client.acceptPane(PaneLayoutFixture.pane("p", workspace: "w", mode: .agent))
    client.openMoves.accept(
      .moveUpdated,
      try JsonValue.encoded(
        updated(
          "m1", .started, side: .target, warnings: [MoveWarning(kind: .model_not_offered)])))
    #expect(
      MoveSheetEntry.arrival(for: "p", in: client)?.lines.first?.hasPrefix("This computer") == true)
    client.moveRoute = route(rig)
    #expect(MoveSheetEntry.arrival(for: "p", in: client)?.lines.first?.hasPrefix("Mac ") == true)
    #expect(MoveSheetEntry.arrival(for: "none", in: client) == nil)
    #expect(MoveSheetEntry.record(for: "p", in: client) == nil)
  }

  /// The sheet of "Bring it back" over the record of `move-1`, in a window that reaches the Linux box.
  @MainActor private func bringingBack(_ rig: MoveRig, socket: String) throws -> (
    EngineClient, MoveSheetModel
  ) {
    let client = EngineClient(socket: socket)
    client.connected = true
    client.acceptPane(movedPane(id: "move-1"))
    client.moveRoute = route(rig)
    let record = try #require(client.openMoves.record(of: movedPane(id: "move-1"), now: Date()))
    return (client, try #require(MoveSheetEntry.bringingBack(record, in: client)))
  }

  @Test("a paused Bring it back can be closed while the pane is still the record that offers it")
  @MainActor func closingAPausedBringBack() async throws {
    let rig = try scriptedRig(
      """
      {"start": {"source": "committed", "target": "arrived"},
       "faults": [{"on": "target move.cancel", "do": "disconnect", "times": 99}]}
      """)
    let (client, model) = try bringingBack(rig, socket: "/tmp/move-record-close.sock")
    try await waitUntil {
      if case .ended(.paused) = model.sheet.stage { true } else { false }
    }
    #expect(model.canDismiss, "the record's card is the way back to it")
    // A pane that is no longer the record has no card to come back by.
    var pane = movedPane(.released, id: "move-1")
    pane.move = nil
    client.acceptPane(pane)
    #expect(!model.canDismiss)
  }

  @Test("Bring it back asks the target first and releases the source after its answer")
  @MainActor func bringingItBack() async throws {
    let rig = try scriptedRig("{\"start\": {\"source\": \"committed\", \"target\": \"arrived\"}}")
    let (_, model) = try bringingBack(rig, socket: "/tmp/move-record-back.sock")
    try await waitUntil {
      if case .ended(.stopped(let lines, _)) = model.sheet.stage {
        lines.first == ClientPolicy.moveCancelled
      } else {
        false
      }
    }
    #expect(
      sent(rig, "target move.cancel").count == 1 && sent(rig, "source move.cancel").count == 1)
  }
}
