import Foundation
import SoyehtProtocol

/// What a pane says of a move that happened (contract 26, sections 5.5 and 10.2): the record the
/// source pane became once the move committed, with "Open there" and "Bring it back". The rules are
/// the desktop client's `move_record`.
public struct MoveRecord: Sendable {
  public let moveId: String
  public let paneId: String
  /// The computer the session went to, as it said it was.
  public let peer: MovePeer
  /// "Moved to {machine}, {time}", or "Moved to {machine}." when no time is known.
  public let text: String

  /// Whether `pane` is a record: its session moved away, and the move it holds is `committed`.
  public static func isOf(_ pane: Pane) -> Bool { pane.move?.state == .committed }
}

/// The record of a pane and what its buttons can do in this window.
public struct MoveRecordCard: Sendable {
  public let record: MoveRecord
  /// "Bring it back" (`.cancelMove`) asks the computer the session went to. With nobody to ask it is
  /// "Release it here anyway" (`.force`), and nothing while the source does not answer either
  /// (`MoveAction.offered`).
  public let action: MoveAction?
  /// Why the record offers what it does: the source does not answer, or the computer the session went
  /// to is not in the window.
  public let note: String?

  init(record: MoveRecord, ends: MoveEnds) {
    self.record = record
    action = MoveAction.offered(side: .source, state: .committed, ends: ends).first
    note =
      ends.silentSource
      ?? (action == .force
        ? MoveWords.fill(ClientPolicy.moveNotInWindow, [("machine", record.peer.name)]) : nil)
  }

  /// The window does not go from the record to the pane on the other computer yet.
  public var openThereReason: String {
    MoveWords.fill(ClientPolicy.moveOpenThereNotYet, [("machine", record.peer.name)])
  }
}

extension MoveOpenMoves {
  /// The record of `pane`, when its session moved away: the move the pane holds is `committed`. The
  /// time is the one this window saw the engine write, else the one the pane carries, else none.
  public func record(of pane: Pane, now: Date) -> MoveRecord? {
    guard MoveRecord.isOf(pane), let held = pane.move else { return nil }
    return MoveRecord(
      moveId: held.moveId, paneId: pane.paneId, peer: held.peer,
      text: MoveWords.record(
        machine: held.peer.name, time: MoveWords.ago(at: committedAt(pane), now: now)))
  }

  /// When the source committed the move `pane` is the record of, as its engine spells a time.
  func committedAt(_ pane: Pane) -> String? {
    guard MoveRecord.isOf(pane), let held = pane.move else { return nil }
    return times.first { $0.moveId == held.moveId }?.at ?? held.at
  }
}
