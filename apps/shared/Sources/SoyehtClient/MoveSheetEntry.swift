import Foundation
import SoyehtProtocol

/// Where a session can be moved from and to (contract 26, section 10.2): the machine in view as the
/// source, and the other machines of the window as the targets, one that is away included.
public struct MoveRoute: Sendable {
  public let source: MoveParty
  public let targets: [MoveComputer]
  /// What the words of a move call the source in this window.
  public let here: String

  public init(source: MoveParty, targets: [MoveComputer], here: String) {
    self.source = source
    self.targets = targets
    self.here = here
  }

  /// The targets known to take a session: one that has not answered may, once it does.
  var takers: Int { targets.count { $0.offersMove == true } }
}

/// Whether "Move to…" is offered for a pane, and the sheet it opens.
public enum MoveSheetEntry {
  /// An agent pane of a connected engine that offers `session-move`, with a computer to move to.
  /// The computers are counted last, only for a pane that could move.
  public static func offered(
    connected: Bool, engineOffersMove: Bool, mode: PaneMode, computers: @autoclosure () -> Int
  ) -> Bool {
    connected && engineOffersMove && mode == .agent && computers() > 0
  }

  /// Whether "Move to…" is offered for `paneId` now: what the Pane menu enables by, and what the
  /// sheet opens by. The record of a session that moved, and one whose move is open, have none.
  @MainActor
  public static func offered(for paneId: String, in client: EngineClient) -> Bool {
    guard let pane = client.pane(paneId), !MoveRecord.isOf(pane),
      !client.openMoves.waits(on: paneId)
    else { return false }
    return offered(
      connected: client.connected, engineOffersMove: client.engineOffers(.session_move),
      mode: pane.mode, computers: client.moveRoute?()?.takers ?? 0)
  }

  /// The sheet of `paneId`, or none when "Move to…" is not offered for it.
  @MainActor
  public static func model(for paneId: String, in client: EngineClient) -> MoveSheetModel? {
    guard offered(for: paneId, in: client), let pane = client.pane(paneId),
      let route = client.moveRoute?()
    else { return nil }
    let harness = pane.agent.flatMap { client.harness(id: $0.harness)?.name } ?? ""
    return MoveSheetModel(
      paneId: paneId, harness: harness, source: route.source, computers: route.targets,
      findsAgain: finder(in: client, paneId: paneId))
  }

  /// The banner of section 10.5 for the selected pane. A move this window cannot finish (the other
  /// end is not one of its computers, or it holds the target's side) is told without buttons. A
  /// pane with no open move reads nothing of the machines: one that answers does not redraw it.
  @MainActor
  public static func banner(for paneId: String?, in client: EngineClient) -> MoveBanner? {
    guard let paneId, client.connected, client.openMoves.waits(on: paneId) else { return nil }
    let route = client.moveRoute?()
    return client.openMoves.banner(
      of: paneId, reaching: route?.targets.map(\.engineId) ?? [],
      here: route?.here ?? ClientPolicy.moveThisComputer)
  }

  @MainActor
  private static func engineIds(in client: EngineClient) -> [String] {
    client.moveRoute?()?.targets.map(\.engineId) ?? []
  }

  /// Whether the person can find a move again after closing the sheet, which is what lets a paused
  /// sheet be closed: the banner offers it to be finished, or the pane is the record of it, whose
  /// card has "Bring it back".
  @MainActor
  private static func finder(in client: EngineClient, paneId: String) -> @MainActor (String) -> Bool
  {
    { [weak client] moveId in
      guard let client else { return false }
      if let held = client.pane(paneId), MoveRecord.isOf(held), held.move?.moveId == moveId {
        return true
      }
      return client.connected
        && client.openMoves.finishable(moveId, reaching: engineIds(in: client))
    }
  }

  /// The sheet over `move`, which did not finish, doing what the banner's button asked: it opens on
  /// the move, over the computer that holds its other end, and finishes it or cancels it.
  @MainActor
  public static func reopening(
    _ move: UnfinishedMove, doing action: MoveAction, in client: EngineClient
  ) -> MoveSheetModel? {
    guard let paneId = move.paneId, let peer = move.peer, move.side == .source else { return nil }
    return reopen(paneId: paneId, moveId: move.moveId, peer: peer, doing: action, in: client)
  }

  /// The record of a pane whose session moved, and what its buttons can do here.
  @MainActor
  public static func record(for paneId: String, in client: EngineClient, now: Date = Date())
    -> MoveRecordCard?
  {
    guard let pane = client.pane(paneId), let record = client.openMoves.record(of: pane, now: now)
    else { return nil }
    let reaches =
      client.connected
      && engineIds(in: client).contains(record.peer.engineId)
    return MoveRecordCard(record: record, canBringBack: reaches)
  }

  /// The arrival of a pane whose session came from another computer. The warnings call this
  /// computer by the name its route gives it, once its engine has answered. Every agent pane asks
  /// this as it is drawn, and one that is no arrival reads nothing of the machines.
  @MainActor
  public static func arrival(for paneId: String, in client: EngineClient, now: Date = Date())
    -> MoveArrivalMarker?
  {
    guard let pane = client.pane(paneId), pane.arrival != nil else { return nil }
    let here = client.moveRoute?()?.here ?? ClientPolicy.moveThisComputer
    return MoveArrivalMarker(of: pane, here: here, now: now)
  }

  /// "Bring it back": the sheet over the committed move, which asks the computer the session went
  /// to to cancel and releases this computer's copy after its own answer (section 8.3).
  @MainActor
  public static func bringingBack(_ record: MoveRecord, in client: EngineClient)
    -> MoveSheetModel?
  {
    reopen(
      paneId: record.paneId, moveId: record.moveId, peer: record.peer, doing: .cancelMove,
      in: client)
  }

  @MainActor
  private static func reopen(
    paneId: String, moveId: String, peer: MovePeer, doing action: MoveAction,
    in client: EngineClient
  ) -> MoveSheetModel? {
    guard let pane = client.pane(paneId), let route = client.moveRoute?(),
      let index = route.targets.map(\.engineId).firstIndex(of: peer.engineId)
    else { return nil }
    let harness = pane.agent.flatMap { client.harness(id: $0.harness)?.name } ?? ""
    let model = MoveSheetModel(
      paneId: paneId, harness: harness, source: route.source, computers: route.targets,
      open: (index, moveId), findsAgain: finder(in: client, paneId: paneId))
    model.decide(action)
    return model
  }
}
