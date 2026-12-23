import Foundation
import SoyehtProtocol

/// What the window says of one saved machine (contract 22, sections 3 and 4.5): its state, the
/// words, the command the person runs once, and which action is offered beside it.
public struct MachineStatus: Sendable, Equatable {
  public enum State: Sendable, Equatable {
    case connecting
    case connected
    /// The line was lost or could not be made, and the client keeps trying.
    case notReachable
    /// The route stopped for a reason that waits for the person ("Try again").
    case needsPerson
    /// Another engine answered than the one first recorded; the person confirms or removes.
    case changed
    /// The engine is already another route of this window.
    case sameEngine
    /// The paired machine revoked this computer's device: the person pairs again.
    case revoked
  }

  public let state: State
  public let text: String
  /// Run once in a terminal, beside the words (`ssh …`, or the command that registers the services).
  public let command: String?
  /// Whether a machine that is out of reach is being dialled now, or the person has just asked.
  public internal(set) var isDialling = false
  public var canTryAgain: Bool { state == .needsPerson }
  /// The words of the button that asks for a dial.
  public var retryTitle: String { isDialling ? "Trying…" : "Try again" }

  static let tryingMinimum: Duration = .milliseconds(ClientPolicy.copiedFeedbackMs)

  /// Whether a press of "Try again" shows as taken: while a dial runs, and for at least
  /// `copiedFeedbackMs` after the press, since a machine that refuses ends the dial at once. The
  /// cases of `contracts/vectors/machine-try-again.json` check it here and on the desktop.
  static func showsTrying(dialling: Bool, sincePress: Duration?) -> Bool {
    dialling || sincePress.map { $0 < tryingMinimum } ?? false
  }
  /// The label of the action that records the new engine, when there is one.
  public var confirmTitle: String? {
    state == .changed ? ClientPolicy.machineEngineChangedConfirm : nil
  }
}

extension MachineHandle {
  public var status: MachineStatus {
    switch client.routeProblem {
    case .route(.revoked, _)?:
      return MachineStatus(state: .revoked, text: ClientPolicy.machineRevoked, command: nil)
    case .route(let reason, let kind)?:
      var text = reason.text
      if let kind { text += " (\(kind))" }
      var command: String?
      if case .ssh(let target) = machine.route { command = reason.command(for: target) }
      return MachineStatus(
        state: .needsPerson, text: text, command: command, isDialling: isTrying(dialling: false))
    case .engine(.changed)?:
      return MachineStatus(state: .changed, text: ClientPolicy.machineEngineChanged, command: nil)
    case .engine(.sameEngine)?:
      return MachineStatus(state: .sameEngine, text: ClientPolicy.machineSameEngine, command: nil)
    default: break
    }
    if client.connected {
      return MachineStatus(state: .connected, text: displayName, command: nil)
    }
    if !client.remote.hasEnded {
      return MachineStatus(
        state: .connecting, text: ActiveProfile.values.connectingText, command: nil)
    }
    // What the last end of the route said: not reachable, no tailnet, or another engine answered.
    let text = client.remote.lastEnd?.text ?? ClientPolicy.machineUnreachable
    return MachineStatus(
      state: .notReachable, text: text, command: nil,
      isDialling: isTrying(dialling: client.remote.dialling))
  }

  /// The person's "Try again", which shows as taken for a moment even when the machine refuses at
  /// once (`MachineStatus.showsTrying`).
  public func tryAgain(at pressed: ContinuousClock.Instant = .now) {
    client.retry()
    retryPressed = pressed
    retryFeedback?.cancel()
    retryFeedback = Task { [weak self] in
      // A sleep throws only when a later press took over.
      do { try await Task.sleep(until: pressed + MachineStatus.tryingMinimum) } catch { return }
      self?.retryPressed = nil
    }
  }

  private func isTrying(dialling: Bool) -> Bool {
    MachineStatus.showsTrying(dialling: dialling, sincePress: retryPressed.map { .now - $0 })
  }

  /// The logout warning to show (`RemoteMachineState.lingerWarning`), unless it was dismissed.
  public var lingerWarning: (text: String, command: String)? {
    lingerDismissed ? nil : client.remote.lingerWarning
  }

  public func dismissLingerWarning() { lingerDismissed = true }

  /// The name the person gave the machine; what the machine calls itself is only a hint.
  public var displayName: String { machine.name }
}
