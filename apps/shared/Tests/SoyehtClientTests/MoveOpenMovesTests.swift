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
  _ id: String, _ state: MoveState, side: MoveSide = .source, pane: String? = "p"
) -> MoveUpdatedEvent {
  MoveUpdatedEvent(
    eventId: "9", at: "2026-12-17T10:00:00Z", moveId: id, side: side, state: state, paneId: pane,
    peer: linuxBox)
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

  @Test("a target that holds an arrival waits for its start, and names this computer")
  func arrival() {
    let moves = held([info("m3", .target, .arrived)])
    #expect(moves.unfinished().count == 1)
    // The peer of an arrival is where the session comes from: the move is to this computer.
    #expect(moves.unfinished(here: "Mac Studio")[0].text == "A move to Mac Studio didn't finish.")
    let source = held([info("m4", .source, .prepared)]).unfinished(here: "Mac Studio")[0]
    #expect(source.text == "A move to Linux box didn't finish.")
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
    let finishable = moves.banner(of: "p", reaching: ["e2"])
    #expect(finishable?.move.moveId == "here" && finishable?.canFinish == true)
    let unreachable = moves.banner(of: "p", reaching: ["e9"])
    #expect(unreachable?.move.moveId == "here" && unreachable?.canFinish == false)
    #expect(moves.banner(of: "r", reaching: ["e2"])?.canFinish == false, "the target's end")
    #expect(moves.banner(of: "none", reaching: ["e2"]) == nil)
    #expect(moves.finishable("here", reaching: ["e2"]) && !moves.finishable("here", reaching: []))
    var committing = held([info("c", .source, .committing, pane: "c")])
    #expect(committing.banner(of: "c", reaching: ["e2"])?.canFinish == true, "the banner shows it")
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
    client.moveRoute = {
      MoveRoute(
        source: MoveParty(
          machine: rig.source, peer: MovePeer(engineId: "e1", name: "Mac")),
        targets: [
          MoveComputer(
            engineId: "e2", name: "Linux box",
            party: MoveParty(machine: rig.target, peer: linuxBox))
        ])
    }
    try client.openMoves.load(snapshot([info("m1", .source, .prepared)]))
    let banner = try #require(MoveSheetEntry.banner(for: "p", in: client))
    #expect(banner.move.moveId == "m1" && banner.canFinish)
    #expect(MoveSheetEntry.banner(for: "other", in: client) == nil)
    client.connected = false
    #expect(MoveSheetEntry.banner(for: "p", in: client) == nil)
    let model = try #require(MoveSheetEntry.reopening(banner.move, doing: .cancelMove, in: client))
    #expect(model.sheet.moveId == "m1" && model.sheet.chosen == 0)
    guard case .moving = model.sheet.stage else {
      Issue.record("\(model.sheet.stage)")
      return
    }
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
}
