import Foundation
import SoyehtProtocol

/// What a pane says of a move that brought it here (contract 26, section 10.2): where the session
/// came from, how the conversation continued and what this computer warned of. The rules are the
/// desktop client's `move_arrival`.
public struct MoveArrivalMarker: Sendable {
  public let moveId: String
  public let paneId: String
  /// The computer the session came from, as it said it was.
  public let peer: MovePeer
  /// "Moved here from {machine}, {time}", or without the time where it is not known.
  public let marker: String
  /// The memory line, then one line for each warning this build can say.
  public let lines: [String]
}

extension MoveArrivalMarker {
  /// The arrival of `pane`, when it is one. The engine writes `Pane.arrival` when the agent starts
  /// and keeps it with the pane (contract 26, section 9.3), so a window that did not see the move
  /// says the same. `here` is the name the warnings give this computer. A continuation this build
  /// does not know is told as a handover, as the desktop does.
  public init?(of pane: Pane, here: String, now: Date) {
    guard let held = pane.arrival else { return nil }
    let names = MoveWords.Names(machine: here)
    self.init(
      moveId: held.moveId, paneId: pane.paneId, peer: held.peer,
      marker: MoveWords.arrived(
        machine: held.peer.name, time: MoveWords.ago(at: held.at, now: now)),
      lines: [MoveWords.memory(native: held.continuation == .native)]
        + (held.warnings ?? []).map { MoveWords.warning($0, names) }.filter { !$0.isEmpty })
  }
}
