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
}

/// What the banner of a pane says and offers.
public struct MoveBanner: Sendable {
  public let move: UnfinishedMove
  /// The buttons (`MoveAction.offered`).
  public let actions: [MoveAction]
  /// Why nothing changes yet, while the machine in view does not answer.
  public let note: String?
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
  /// When the engine last wrote each move this window saw change, as the engine spells a time (the
  /// record says "Moved to {machine}, 5m ago" by it). The oldest is let go of past
  /// `x-clientPolicy.caps.heldMoveNotes`.
  private(set) var times: [(moveId: String, at: String)] = []
  /// Choices the person made on a sheet that closed while the move was paused, so Finish from the
  /// banner keeps the project, clone flag, trust decision, and run flags.
  private var choices: [String: MoveChoice] = [:]

  public init() {}

  /// Remembers the person's choices for an open move when its paused sheet closes.
  public mutating func remember(moveId: String, choice: MoveChoice) {
    choices[moveId] = choice
  }

  func choice(for moveId: String) -> MoveChoice? { choices[moveId] }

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
    times.removeAll { $0.moveId == event.moveId }
    times.append((event.moveId, event.at))
    if times.count > ClientPolicy.capsHeldMoveNotes { times.removeFirst() }
    open.removeAll { $0.moveId == event.moveId }
    guard !Self.isFinal(event.state) else {
      choices.removeValue(forKey: event.moveId)
      return
    }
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

  /// Whether a move of `paneId` waits for the person: the pane has a banner.
  func waits(on paneId: String) -> Bool {
    open.contains { $0.paneId == paneId && Self.waits($0) }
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

  /// The banner of `paneId`: its unfinished move, preferring one this window can finish. `ends` says
  /// where the ends of a move to an engine are for the window.
  @MainActor
  func banner(of paneId: String, here: String, ends: (String?) -> MoveEnds) -> MoveBanner? {
    let banners = unfinished(here: here).filter { $0.paneId == paneId }.map { move in
      let ends = ends(move.peer?.engineId)
      return MoveBanner(
        move: move, actions: MoveAction.offered(side: move.side, state: move.state, ends: ends),
        note: ends.silentSource)
    }
    return banners.first { $0.actions.contains(.finish) } ?? banners.first
  }
}
