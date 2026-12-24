import Foundation
import SoyehtProtocol

/// What "Remove" does about a machine that a move may start from (contract 26, section 10.2). Its
/// engine holds the session, and nobody here could ask it once the machine is forgotten; a machine
/// that never comes back can still be removed. The cases are `contracts/vectors/machine-remove.json`.
public enum MachineRemoval: Sendable, Equatable {
  /// The ordinary question.
  case asks
  /// The machine is away: the question says that the move stays open there.
  case asksAboutTheMove
  /// The machine answers, so the move is finished or cancelled first.
  case refuses

  static func of(_ machine: MachineStatus.State, moveOpen: Bool) -> MachineRemoval {
    guard moveOpen else { return .asks }
    switch machine {
    case .connected: return .refuses
    case .connecting, .notReachable, .needsPerson: return .asksAboutTheMove
    // Nothing could be decided there any more, or it is the engine of another entry.
    case .revoked, .changed, .sameEngine: return .asks
    }
  }

  /// What the question adds about the move.
  public var note: String? {
    self == .asksAboutTheMove ? ClientPolicy.machineRemoveMoveAway : nil
  }
}

extension MachineRegistry {
  /// The machines a session of `source` can move between (contract 26, section 10.2): `source`, and
  /// every other machine whose engine this client has recorded, one that is away included. None
  /// while the engine of `source` is not known. Everything read here is observed, so a view that
  /// asks is drawn again when a machine is added, answers for the first time or is removed.
  func moveRoute(from source: EngineIdentities.Holder) -> MoveRoute? {
    var here: MoveComputer?
    var others: [MoveComputer] = []
    for (holder, engineId) in identities.engines(in: [.local] + handles.map { .machine($0.id) }) {
      guard let computer = computer(holder, engineId: engineId) else { continue }
      if holder == source { here = computer } else { others.append(computer) }
    }
    return here.map { MoveRoute(source: $0, targets: others) }
  }

  /// What "Remove" does about the machine `id` now (`MachineRemoval`). An open move is one that
  /// starts on the machine, as its engine last told, and whose pane offers something while the machine
  /// answers: its source ends it alone when the other computer is not in the window (section 8.3).
  public func removal(of id: String) -> MachineRemoval {
    guard let handle = handles.first(where: { $0.id == id }) else { return .asks }
    let others = moveRoute(from: .machine(id))?.targets.map(\.engineId) ?? []
    let moveOpen = handle.client.openMoves.unfinished().contains { move in
      let ends = MoveEnds(reaches: others.contains { $0 == move.peer?.engineId })
      return !MoveAction.offered(side: move.side, state: move.state, ends: ends).isEmpty
    }
    return .of(handle.status.state, moveOpen: moveOpen)
  }

  /// Refuses to forget the machine `id` while an open move keeps it. `leavingMoveOpen` is what the
  /// person confirmed for a machine that was away, and it does not hold once the machine answers.
  func keepForAMove(_ id: String, leavingMoveOpen: Bool) throws {
    switch removal(of: id) {
    case .asks: return
    case .asksAboutTheMove where leavingMoveOpen: return
    case .asksAboutTheMove, .refuses: throw MachineError.moveOpen
    }
  }

  /// A machine as an end of a move. The other engine keeps the name and shows it on its own
  /// machine, where "this computer" would be another one: this computer goes by the name its own
  /// engine gives it, and a saved machine by the name the person gave it.
  private func computer(_ holder: EngineIdentities.Holder, engineId: String) -> MoveComputer? {
    let client: EngineClient
    let name: String?
    switch holder {
    case .local: (client, name) = (local, local.machineName)
    case .machine(let id):
      guard let handle = handles.first(where: { $0.id == id }) else { return nil }
      (client, name) = (handle.client, handle.displayName)
    }
    // Only this computer can have no name: a saved machine always has one.
    return MoveComputer(
      engineId: engineId, name: name ?? ClientPolicy.moveThisComputer,
      party: MoveParty(
        machine: EngineMoveMachine(client: client),
        peer: MovePeer(engineId: engineId, name: name ?? ClientPolicy.moveAnotherComputer)),
      offersMove: client.lastOffered?.contains(EngineCapability.session_move.rawValue))
  }
}
