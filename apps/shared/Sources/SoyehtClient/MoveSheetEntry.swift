import Foundation
import SoyehtProtocol

/// Where a session can be moved from and to (contract 26, section 10.2): the machine in view as the
/// source, and the other machines of the window as the targets, one that is away included.
public struct MoveRoute: Sendable {
  public let source: MoveParty
  public let targets: [MoveComputer]
  /// What the words of a move call the source in this window.
  public let here: String
  /// The time its moves are carried by.
  var time: any MoveTime = MoveSystemTime()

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
    return sheet(of: pane, from: route, to: route.targets, in: client)
  }

  /// The banner of section 10.5 for the selected pane, also while its machine does not answer: it is
  /// the way back to a sheet the person closed. A move this window can do nothing about (it holds the
  /// target's side, say) is told without buttons. A pane with no open move reads nothing of the
  /// machines: one that answers does not redraw it.
  @MainActor
  public static func banner(for paneId: String?, in client: EngineClient) -> MoveBanner? {
    guard let paneId, client.openMoves.waits(on: paneId) else { return nil }
    return client.openMoves.banner(
      of: paneId, here: client.moveRoute?()?.here ?? ClientPolicy.moveThisComputer
    ) { ends(of: paneId, to: $0, in: client) }
  }

  /// Where the ends of a move of `paneId` to the engine `peer` are for this window now.
  @MainActor
  private static func ends(of paneId: String, to peer: String?, in client: EngineClient)
    -> MoveEnds
  {
    let route = client.moveRoute?()
    return MoveEnds(
      source: route?.here ?? ClientPolicy.moveThisComputer, answers: client.connected,
      reaches: route?.targets.contains { $0.engineId == peer } == true,
      committedAt: client.pane(paneId).flatMap { client.openMoves.committedAt($0) })
  }

  /// The sheet over `move`, which did not finish, doing what the banner's button asked: it opens on
  /// the move, over the computer that holds its other end, and finishes it or cancels it.
  @MainActor
  public static func reopening(
    _ move: UnfinishedMove, doing action: MoveAction, in client: EngineClient
  ) -> MoveSheetModel? {
    guard let paneId = move.paneId, let peer = move.peer else { return nil }
    return reopen(
      (paneId, move.moveId, peer), at: (move.side, move.state), doing: action, in: client)
  }

  /// The record of a pane whose session moved, and what its buttons can do here.
  @MainActor
  public static func record(for paneId: String, in client: EngineClient, now: Date = Date())
    -> MoveRecordCard?
  {
    guard let pane = client.pane(paneId), let record = client.openMoves.record(of: pane, now: now)
    else { return nil }
    return MoveRecordCard(
      record: record, ends: ends(of: paneId, to: record.peer.engineId, in: client))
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

  /// The sheet of a record's button. "Bring it back" is the sheet over the committed move, which asks
  /// the computer the session went to to cancel and releases this computer's copy after its own answer
  /// (section 8.3); "Release it here anyway" asks the person first.
  @MainActor
  public static func answering(_ card: MoveRecordCard, in client: EngineClient) -> MoveSheetModel? {
    guard let action = card.action else { return nil }
    let record = card.record
    return reopen(
      (record.paneId, record.moveId, record.peer), at: (.source, .committed), doing: action,
      in: client)
  }

  /// The sheet over a move that is open, doing `action` when the pane still offers it: the window may
  /// have changed since the button was drawn.
  @MainActor
  private static func reopen(
    _ move: (paneId: String, id: String, peer: MovePeer),
    at held: (side: MoveSide, state: MoveState), doing action: MoveAction, in client: EngineClient
  ) -> MoveSheetModel? {
    let ends = ends(of: move.paneId, to: move.peer.engineId, in: client)
    guard let pane = client.pane(move.paneId), let route = client.moveRoute?(),
      MoveAction.offered(side: held.side, state: held.state, ends: ends).contains(action)
    else { return nil }
    let computers = route.targets + (ends.reaches ? [] : [.unreachable(move.peer)])
    guard let index = computers.firstIndex(where: { $0.engineId == move.peer.engineId })
    else { return nil }
    let model = sheet(of: pane, from: route, to: computers, open: (index, move.id), in: client)
    if action == .force { model.askRelease() } else { model.decide(action) }
    return model
  }

  @MainActor
  private static func sheet(
    of pane: Pane, from route: MoveRoute, to computers: [MoveComputer],
    open: (index: Int, moveId: String)? = nil, in client: EngineClient
  ) -> MoveSheetModel {
    let paneId = pane.paneId
    return MoveSheetModel(
      paneId: paneId, harness: pane.agent.flatMap { client.harness(id: $0.harness)?.name } ?? "",
      source: route.source, computers: computers, open: open,
      ends: { [weak client] peer in
        client.map { ends(of: paneId, to: peer, in: $0) }
          ?? MoveEnds(answers: false, reaches: false)
      }, time: route.time)
  }
}
