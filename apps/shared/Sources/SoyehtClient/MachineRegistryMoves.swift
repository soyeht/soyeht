import Foundation
import SoyehtProtocol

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
    return here.map { MoveRoute(source: $0.party, targets: others, here: $0.name) }
  }

  /// Whether a move that starts on the machine `id` is not over and this window can decide it, now
  /// or when the machine answers again (contract 26, section 10.2). The machine's engine holds the
  /// session, and nobody here could ask it once the machine is forgotten. An engine that will not
  /// let this computer in again is not asked anyway, so its machine can be removed.
  public func isMovingFrom(_ id: String) -> Bool {
    guard let client = handles.first(where: { $0.id == id })?.client,
      let route = moveRoute(from: .machine(id))
    else { return false }
    switch client.routeProblem {
    case .route(.revoked, _)?, .engine?: return false
    default: break
    }
    let others = route.targets.map(\.engineId)
    return client.openMoves.unfinished().contains { $0.otherEnd(among: others) != nil }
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
