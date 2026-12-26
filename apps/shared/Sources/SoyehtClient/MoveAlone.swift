import Foundation
import SoyehtProtocol

/// A move that waits with an end missing (contract 26, sections 8.3, 10.2 and 10.5): what its pane
/// offers, by one rule the banner and the record share, and the end of the move that nobody can ask.
/// The rules are the `alone` section of `contracts/vectors/move.json`.

/// Where the two ends of a move are for this window, as its pane and its sheet say it.
public struct MoveEnds: Sendable, Equatable {
  /// What this window calls the source, which is the machine in view.
  public var source: String
  /// The source answers.
  public var answers: Bool
  /// The other end is a machine of the window. One that does not answer still is.
  public var reaches: Bool
  /// When the source committed the move, as its engine spells a time.
  public var committedAt: String?

  public init(
    source: String = ClientPolicy.moveThisComputer, answers: Bool = true, reaches: Bool = true,
    committedAt: String? = nil
  ) {
    self.source = source
    self.answers = answers
    self.reaches = reaches
    self.committedAt = committedAt
  }

  /// What the pane says while the source does not answer: why nothing here changes yet.
  var silentSource: String? {
    answers ? nil : MoveWords.fill(ClientPolicy.moveUnreachable, [("machine", source)])
  }
}

extension MoveAction {
  /// What the pane of a move that waits for the person offers. With no computer to ask, a move that
  /// did not commit is cancelled on the source alone, and one that did is released by force. On a
  /// source that is committing the cancel is no promise: the button reads the source again first, and
  /// sends nothing while the commit runs.
  static func offered(side: MoveSide, state: MoveState, ends: MoveEnds) -> [MoveAction] {
    guard side == .source else { return [] }
    if ends.reaches { return state == .committed ? [.cancelMove] : [.finish, .cancelMove] }
    guard ends.answers else { return [] }
    switch state {
    case .committed: return [.force]
    case .preparing, .prepared, .committing: return [.cancelMove]
    default: return []
    }
  }
}

/// What a paused sheet says and offers.
public struct MovePausedPage: Sendable, Equatable {
  public let lines: [String]
  public let actions: [MoveAction]
}

extension MoveComputer {
  /// The other end of a move, when the window has no way to it: nobody can ask it.
  static func unreachable(_ peer: MovePeer) -> MoveComputer {
    MoveComputer(
      engineId: peer.engineId, name: peer.name,
      party: MoveParty(machine: MoveUnreachable(), peer: peer), offersMove: nil)
  }
}

private struct MoveUnreachable: MoveMachine {
  func call(_ method: RequestMethod, _ params: JsonValue) async throws -> JsonValue {
    throw MoveMachineFailure.lost
  }
  func upload(_ method: RequestMethod, _ params: JsonValue, bytes: Data) async throws -> JsonValue {
    throw MoveMachineFailure.lost
  }
  func download(_ method: RequestMethod, _ params: JsonValue) async throws -> (JsonValue, Data) {
    throw MoveMachineFailure.lost
  }
  var capabilities: [String]? { nil }
  func nextUpdate(moveId: String, within: Duration) async -> MoveUpdatedEvent? { nil }
  func preparedManifest(moveId: String) -> MoveManifest? { nil }
}

extension MoveWords {
  /// When a source that committed at `at` and refused a release lets go of the session, as the person
  /// reads it at `now`, both in seconds since the epoch: whole minutes, never less than are left. With
  /// no `at`, or with two clocks that disagree, it is the whole lease, after which no refusal is left.
  static func releaseIn(at: Double?, now: Double, source: String) -> String {
    let lease = Double(ProtocolLimits.moveLeaseSec)
    let left = at.map { $0 + lease - now }.flatMap { 0 < $0 && $0 <= lease ? $0 : nil } ?? lease
    let duration = UsageTimeText.duration((left / 60).rounded(.up) * 60)
    return fill(ClientPolicy.moveReleaseIn, [("source", source), ("duration", duration)])
  }
}
