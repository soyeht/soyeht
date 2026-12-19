import SoyehtProtocol

/// Where a session can be moved from and to (contract 26, section 10.1): this computer's engine as
/// the source, and the engines of the computers the person has paired (contract 22) as the targets.
public struct MoveRoute: Sendable {
  public let source: MoveParty
  public let targets: [MoveComputer]

  public init(source: MoveParty, targets: [MoveComputer]) {
    self.source = source
    self.targets = targets
  }
}

/// Whether "Move to…" is offered for a pane, and the sheet it opens.
public enum MoveSheetEntry {
  /// An agent pane of a connected engine that offers `session-move`, with a computer to move to.
  public static func offered(
    connected: Bool, engineOffersMove: Bool, mode: PaneMode, computers: Int
  ) -> Bool {
    connected && engineOffersMove && mode == .agent && computers > 0
  }

  /// The sheet of `paneId`, or none when "Move to…" is not offered for it.
  @MainActor
  public static func model(for paneId: String, in client: EngineClient) -> MoveSheetModel? {
    guard let pane = client.pane(paneId), let route = client.moveRoute?(),
      offered(
        connected: client.connected, engineOffersMove: client.engineOffers(.session_move),
        mode: pane.mode, computers: route.targets.count)
    else { return nil }
    let harness = pane.agent.flatMap { client.harness(id: $0.harness)?.name } ?? ""
    return MoveSheetModel(
      paneId: paneId, harness: harness, source: route.source, computers: route.targets)
  }

  /// The move of the selected pane that the banner of section 10.5 offers to finish, with the
  /// computers this window reaches; `driving` is the move the window's own sheet runs.
  @MainActor
  public static func banner(for paneId: String?, in client: EngineClient, driving: String?)
    -> UnfinishedMove?
  {
    guard let paneId, client.connected, let route = client.moveRoute?() else { return nil }
    return client.openMoves.banner(
      of: paneId, reaching: route.targets.map(\.engineId), driving: Set(driving.map { [$0] } ?? []))
  }

  /// The sheet over `move`, which did not finish, doing what the banner's button asked: it opens on
  /// the move, over the computer that holds its other end, and finishes it or cancels it.
  @MainActor
  public static func reopening(
    _ move: UnfinishedMove, doing action: MoveAction, in client: EngineClient
  ) -> MoveSheetModel? {
    guard let paneId = move.paneId, client.pane(paneId) != nil, let route = client.moveRoute?(),
      let index = move.otherEnd(among: route.targets.map(\.engineId))
    else { return nil }
    let pane = client.pane(paneId)
    let harness = pane?.agent.flatMap { client.harness(id: $0.harness)?.name } ?? ""
    let model = MoveSheetModel(
      paneId: paneId, harness: harness, source: route.source, computers: route.targets,
      open: (index, move.moveId))
    model.decide(action)
    return model
  }
}
