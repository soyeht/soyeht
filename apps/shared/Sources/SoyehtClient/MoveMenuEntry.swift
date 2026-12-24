import SoyehtProtocol

/// One engine of a window and whether it takes and gives sessions, as it last answered: none for one
/// that has not answered since the window opened.
struct MoveOffer: Sendable, Equatable {
  let name: String
  let offersMove: Bool?
}

/// The item "Move to…" of the Pane menu (contract 26, section 10.2): whether it works, and when it does
/// not, the sentence that says why. The rule is the `menu` section of `contracts/vectors/move.json`,
/// which the Windows and Linux app passes too.
public enum MoveMenuEntry: Sendable, Equatable {
  case enabled
  /// Dimmed, with the reason when there is one.
  case disabled(String?)

  /// The entry of a pane. The computers are read last, only for a pane that could move.
  static func of(
    mode: PaneMode, movedTo: String?, moving: Bool, connected: Bool,
    offers: () -> (source: MoveOffer, others: [MoveOffer])?
  ) -> MoveMenuEntry {
    switch mode {
    case .agent: break
    case .terminal: return .disabled(ClientPolicy.moveRefusalNotAnAgentPane)
    // The sentence is about a terminal, and a page or a file has no conversation to speak of.
    default: return .disabled(nil)
    }
    if let movedTo { return .disabled(said(ClientPolicy.moveRefusalAlreadyMoved, movedTo)) }
    if moving { return .disabled(ClientPolicy.moveRefusalAlreadyMoving) }
    if let obstacle = obstacle(offers()) { return .disabled(obstacle) }
    return connected ? .enabled : .disabled(nil)
  }

  /// Why no session of the machine in view can move now; none when at least one other computer is known
  /// to take one.
  private static func obstacle(_ offers: (source: MoveOffer, others: [MoveOffer])?) -> String? {
    guard let (source, others) = offers, let first = others.first else {
      return ClientPolicy.moveNoComputers
    }
    if source.offersMove == false { return said(ClientPolicy.moveRefusalEngineTooOld, source.name) }
    if others.contains(where: { $0.offersMove == true }) { return nil }
    // One that has not answered may take a session once it does.
    if let silent = others.first(where: { $0.offersMove == nil }) {
      return said(ClientPolicy.moveUnreachable, silent.name)
    }
    return said(ClientPolicy.moveRefusalEngineTooOld, first.name)
  }

  private static func said(_ text: String, _ machine: String) -> String {
    MoveWords.fill(text, [("machine", machine)])
  }
}
