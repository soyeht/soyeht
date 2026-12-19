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

  /// Whether `pane` is an arrival: the session it holds was started here by a move.
  public static func isOf(_ pane: Pane) -> Bool { pane.move?.state == .started }
}

extension MoveOpenMoves {
  /// The arrival of `pane`, when its move is `started`. `here` is the name the warnings give this
  /// computer. A continuation this build does not know is told as a handover, as the desktop does.
  public func arrival(of pane: Pane, here: String, now: Date) -> MoveArrivalMarker? {
    guard MoveArrivalMarker.isOf(pane), let held = pane.move else { return nil }
    let note = notes.first { $0.moveId == held.moveId }
    var lines: [String] = []
    if let continuation = note?.continuation {
      lines.append(MoveWords.memory(native: continuation == .native))
    }
    let names = MoveWords.Names(machine: here)
    lines += (note?.warnings ?? []).map { MoveWords.warning($0, names) }.filter { !$0.isEmpty }
    return MoveArrivalMarker(
      moveId: held.moveId, paneId: pane.paneId, peer: held.peer,
      marker: MoveWords.arrived(machine: held.peer.name, time: ago(held, now: now)),
      lines: lines)
  }
}
