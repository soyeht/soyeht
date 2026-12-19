import Foundation
import SoyehtProtocol

/// The moves of this engine's sessions on the wire: the snapshot lists the ones that are not
/// final, and `move.updated` changes them. The carrier of a move reads the same events from
/// `moves`.
extension EngineClient {
  func applyMoveSnapshot(_ sections: [String: [JsonValue]]) throws {
    openMoves.load(
      try (sections[SnapshotSection.moves.rawValue] ?? []).map { try $0.decoded(MoveInfo.self) })
  }

  func applyMoveEvent(_ eventName: EventName, _ params: JsonValue) throws {
    moves.accept(eventName, params)
    openMoves.apply(try params.decoded(MoveUpdatedEvent.self))
  }
}
