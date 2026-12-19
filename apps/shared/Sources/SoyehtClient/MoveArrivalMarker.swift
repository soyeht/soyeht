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

extension MoveOpenMoves {
  /// The arrival of the pane `paneId`, when this window saw its move start there: the engine keeps
  /// no move on a pane that started (contract 26, section 9.3), so the target's `started` event is
  /// what says it. `here` is the name the warnings give this computer. A continuation this build
  /// does not know is told as a handover, as the desktop does.
  public func arrival(of paneId: String, here: String, now: Date) -> MoveArrivalMarker? {
    guard let note = notes.first(where: { $0.arrival?.paneId == paneId }),
      let peer = note.arrival?.peer
    else { return nil }
    var lines: [String] = []
    if let continuation = note.continuation {
      lines.append(MoveWords.memory(native: continuation == .native))
    }
    let names = MoveWords.Names(machine: here)
    lines += note.warnings.map { MoveWords.warning($0, names) }.filter { !$0.isEmpty }
    let ago = UsageTimestamp.date(from: note.at).map {
      MoveWords.ago(at: $0.timeIntervalSince1970, now: now.timeIntervalSince1970)
    }
    return MoveArrivalMarker(
      moveId: note.moveId, paneId: paneId, peer: peer,
      marker: MoveWords.arrived(machine: peer.name, time: ago), lines: lines)
  }
}
