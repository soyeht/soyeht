import Foundation
import SoyehtProtocol

/// A move that waits for the person (contract 26, section 10.5): the banner of its pane says
/// "A move to {machine} didn't finish." with Finish and Cancel the move.
public struct UnfinishedMove: Sendable {
  public let moveId: String
  public let paneId: String?
  public let side: MoveSide
  public let state: MoveState
  /// The other computer, as it said it was.
  public let peer: MovePeer?
  /// "A move to {machine} didn't finish."
  public let text: String

  /// Where the other end of the move is among `engineIds`, when this window can finish it: the
  /// carrier starts from this computer's end of a move, so the move must be the source's here and
  /// the computer it went to one the window reaches. The banner shows its buttons by this and the
  /// sheet opens by it: one rule.
  public func otherEnd(among engineIds: [String]) -> Int? {
    guard side == .source, let peer else { return nil }
    return engineIds.firstIndex(of: peer.engineId)
  }
}

/// What the banner of a pane says and whether it has the buttons.
public struct MoveBanner: Sendable {
  public let move: UnfinishedMove
  /// Finish and Cancel the move are offered: this window reaches the move's other end.
  public let canFinish: Bool
}

/// The moves of this engine's sessions that are not final, as the snapshot lists them and the
/// `move.updated` events change them (the desktop client's `state::moves`).
public struct MoveOpenMoves: Sendable {
  private struct Open: Sendable {
    let moveId: String
    let side: MoveSide
    let state: MoveState
    let paneId: String?
    let peer: MovePeer?
  }

  private var open: [Open] = []
  /// What the last event of a move said besides its state: when the engine wrote it, as the engine
  /// spells a time (the record says "Moved to {machine}, 5m ago" by it), and, from the target, how
  /// the conversation continued and what it warned of (the arrival says them).
  struct Note: Sendable {
    let moveId: String
    let at: String
    let continuation: MoveContinuation?
    let warnings: [MoveWarning]
    /// The pane a session arrived in and where it came from. The target's `started` event says it
    /// and is the only place that does: the engine clears `Pane.move` when the agent starts (contract
    /// 26, section 9.3), and the transcript keeps its own line, "Moved here from {machine}".
    let arrival: (paneId: String, peer: MovePeer)?
  }

  /// The newest note of each move this window saw change; the oldest is let go of past `heldNotes`.
  private(set) var notes: [Note] = []
  static let heldNotes = 32

  public init() {}

  /// The moves the snapshot lists as not final.
  mutating func load(_ sections: [String: [JsonValue]]) throws {
    open = try (sections[SnapshotSection.moves.rawValue] ?? []).map {
      let info = try $0.decoded(MoveInfo.self)
      return Open(
        moveId: info.moveId, side: info.side, state: info.state, paneId: info.paneId,
        peer: info.peer)
    }
  }

  /// A `move.updated` event changed a move: it is held while it is not final, and let go of once
  /// it is. An event this build cannot read is not one it can act on.
  mutating func accept(_ name: EventName, _ params: JsonValue) {
    guard name == .moveUpdated else { return }
    do {
      apply(try params.decoded(MoveUpdatedEvent.self))
    } catch {
      // The carrier asks the engine, and the next snapshot lists the move.
      return
    }
  }

  mutating func apply(_ event: MoveUpdatedEvent) {
    // An event that says nothing of a field keeps what an earlier one said: the target's `arrived`
    // carries the warnings and its `started` the continuation.
    let before = notes.first { $0.moveId == event.moveId }
    notes.removeAll { $0.moveId == event.moveId }
    var arrival = before?.arrival
    if event.side == .target, event.state == .started, let paneId = event.paneId,
      let peer = event.peer
    {
      arrival = (paneId, peer)
    }
    notes.append(
      Note(
        moveId: event.moveId, at: event.at,
        continuation: event.continuation ?? before?.continuation,
        warnings: event.warnings ?? before?.warnings ?? [], arrival: arrival))
    if notes.count > Self.heldNotes { notes.removeFirst() }
    open.removeAll { $0.moveId == event.moveId }
    guard !Self.isFinal(event.state) else { return }
    open.append(
      Open(
        moveId: event.moveId, side: event.side, state: event.state, paneId: event.paneId,
        peer: event.peer))
  }

  private static func isFinal(_ state: MoveState) -> Bool {
    switch state {
    case .released, .cancelled, .started: true
    default: false
    }
  }

  /// A move whose carrier has not finished with it: not the record a committed source is.
  private static func waits(_ move: Open) -> Bool {
    switch move.side {
    case .source:
      switch move.state {
      case .preparing, .prepared, .committing: true
      default: false
      }
    case .target: !isFinal(move.state)
    }
  }

  /// The moves that wait for the person. The banner is not drawn while this window's own sheet is
  /// open, so a move the sheet runs is never shown as unfinished. A move to `here`, this computer,
  /// is the target's side: its peer is the computer the session comes from, so the text names this
  /// one, the computer the move is to.
  public func unfinished(here: String = ClientPolicy.moveThisComputer) -> [UnfinishedMove] {
    open.filter { Self.waits($0) }.map {
      UnfinishedMove(
        moveId: $0.moveId, paneId: $0.paneId, side: $0.side, state: $0.state, peer: $0.peer,
        text: MoveWords.unfinished(machine: $0.side == .target ? here : $0.peer?.name ?? ""))
    }
  }

  /// The banner of `paneId`: its unfinished move, preferring one this window can finish (the other
  /// end is among `engineIds`). Any other is told without buttons, as the desktop client tells it.
  public func banner(of paneId: String, reaching engineIds: [String], here: String) -> MoveBanner? {
    let moves = unfinished(here: here).filter { $0.paneId == paneId }
    guard
      let move = moves.first(where: { $0.otherEnd(among: engineIds) != nil }) ?? moves.first
    else { return nil }
    return MoveBanner(move: move, canFinish: move.otherEnd(among: engineIds) != nil)
  }

  /// Whether the banner offers `moveId` to be finished later, which is what lets a paused sheet be
  /// closed. A source that is `committing` is not: it resolves on its own to `committed`, which no
  /// banner shows, so closing then would leave the session running nowhere with no way back.
  public func finishable(_ moveId: String, reaching engineIds: [String]) -> Bool {
    unfinished().contains {
      $0.moveId == moveId && $0.otherEnd(among: engineIds) != nil
        && ($0.state == .preparing || $0.state == .prepared)
    }
  }
}
