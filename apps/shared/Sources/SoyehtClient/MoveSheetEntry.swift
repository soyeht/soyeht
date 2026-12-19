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
}
