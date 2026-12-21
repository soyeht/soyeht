import Foundation
import Observation
import SoyehtProtocol

/// One message going from a pane to another, as the headers of the two panes show it for a moment.
public struct AgentMessageFlow: Equatable, Sendable {
  public enum Direction: String, Sendable {
    /// This pane wrote the message: the chip points at the recipient.
    case sent
    /// This pane received it: the chip points back at the sender and the pane is lit.
    case received
  }

  public let direction: Direction
  /// The name of the other pane.
  public let peer: String
  /// Tells one flow of a pane from the next, so the end of an old one never clears a newer one.
  let sequence: UInt64

  /// The chip: an arrow away from this pane for the sender, towards it for the receiver.
  public var text: String { AgentMessageFlowPresentation.text(direction, peer: peer) }

  public var accessibilityLabel: String {
    switch direction {
    case .sent: "Message sent to \(peer)"
    case .received: "Message from \(peer)"
    }
  }
}

/// What the two headers say of a message between agents (`contracts/vectors/agent-message-flow.json`,
/// which the desktop client passes as well).
public enum AgentMessageFlowPresentation {
  /// What the chip says when the engine did not name the other pane.
  static let unnamedPeer = "agent"

  /// One header's side of a message: the pane, which way the message went for it, and the other pane.
  public struct End: Equatable, Sendable {
    public let paneId: String
    public let direction: AgentMessageFlow.Direction
    public let peer: String

    public var text: String { AgentMessageFlowPresentation.text(direction, peer: peer) }
  }

  public struct Ends: Equatable, Sendable {
    public let sender: End
    public let receiver: End
  }

  public static func text(_ direction: AgentMessageFlow.Direction, peer: String) -> String {
    switch direction {
    case .sent: "→ \(peer)"
    case .received: "← \(peer)"
    }
  }

  /// The two chips of a message another pane sent, or none for an event that is not one.
  public static func ends(of event: PaneQueuedEvent) -> Ends? {
    guard let sender = event.agentMessage, sender.paneId != event.paneId else { return nil }
    return Ends(
      sender: End(
        paneId: sender.paneId, direction: .sent, peer: named(event.paneName)),
      receiver: End(paneId: event.paneId, direction: .received, peer: sender.displayName))
  }

  private static func named(_ name: String?) -> String {
    let trimmed = name?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
    return trimmed.isEmpty ? unnamedPeer : trimmed
  }

  /// A message the engine published longer ago than the chip stays is one a reconnect replays,
  /// not one that is happening now.
  static func isCurrent(at: String, now: Date, hold: TimeInterval) -> Bool {
    guard let date = UsageTimestamp.date(from: at) else { return false }
    return now.timeIntervalSince(date) < hold
  }
}

/// What a pane shows of the message it last sent or received, one cell for each pane so a message
/// redraws the headers of its two panes and no other.
@MainActor
public final class AgentMessageFlowStore {
  @MainActor @Observable
  final class Cell {
    var flow: AgentMessageFlow?
  }

  private var cells: [String: Cell] = [:]
  private var sequence: UInt64 = 0
  private let hold: Duration
  private let now: () -> Date
  private let sleep: @MainActor (Duration) async throws -> Void

  /// `sleep` is how a chip waits out its hold; a test passes one it releases itself.
  public init(
    hold: Duration = .seconds(ClientPolicy.messageFlowSeconds),
    now: @escaping () -> Date = Date.init,
    sleep: @escaping @MainActor (Duration) async throws -> Void = { try await Task.sleep(for: $0) }
  ) {
    self.hold = hold
    self.now = now
    self.sleep = sleep
  }

  /// The flow the pane's header shows now; reading it follows this pane alone.
  public func flow(for paneId: String) -> AgentMessageFlow? { cell(paneId).flow }

  private func cell(_ paneId: String) -> Cell {
    if let cell = cells[paneId] { return cell }
    let cell = Cell()
    cells[paneId] = cell
    return cell
  }

  func note(_ event: PaneQueuedEvent) {
    guard let ends = AgentMessageFlowPresentation.ends(of: event),
      AgentMessageFlowPresentation.isCurrent(
        at: event.at, now: now(), hold: hold.timeInterval)
    else { return }
    sequence &+= 1
    for end in [ends.sender, ends.receiver] {
      show(
        AgentMessageFlow(direction: end.direction, peer: end.peer, sequence: sequence),
        in: end.paneId)
    }
  }

  func forget(_ paneId: String) { cells.removeValue(forKey: paneId) }

  func removeAll() { cells.removeAll() }

  private func show(_ flow: AgentMessageFlow, in paneId: String) {
    let cell = cell(paneId)
    cell.flow = flow
    let hold = hold
    let sleep = sleep
    Task { @MainActor [weak cell] in
      do {
        try await sleep(hold)
      } catch {
        return  // Cancelled with the app: nothing is left to hide.
      }
      if cell?.flow?.sequence == flow.sequence { cell?.flow = nil }
    }
  }
}

extension Duration {
  fileprivate var timeInterval: TimeInterval {
    Double(components.seconds) + Double(components.attoseconds) / 1e18
  }
}
