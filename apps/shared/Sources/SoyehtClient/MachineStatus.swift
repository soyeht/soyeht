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
  public var canTryAgain: Bool { state == .needsPerson }
  /// The label of the action that records the new engine, when there is one.
  public var confirmTitle: String? {
    state == .changed ? ClientPolicy.machineEngineChangedConfirm : nil
  }
  /// Its workspaces stay shown as last known and take no input.
  public var takesInput: Bool { state == .connected }
}

extension MachineHandle {
  public var status: MachineStatus {
    switch client.routeProblem {
    case .route(let reason, let kind)?:
      var text = reason.text
      if let kind { text += " (\(kind))" }
      var command: String?
      if case .ssh(let target) = machine.route { command = reason.command(for: target) }
      return MachineStatus(state: .needsPerson, text: text, command: command)
    case .engine(.changed)?:
      return MachineStatus(state: .changed, text: ClientPolicy.machineEngineChanged, command: nil)
    case .engine(.sameEngine)?:
      return MachineStatus(state: .sameEngine, text: ClientPolicy.machineSameEngine, command: nil)
    default: break
    }
    if client.credentialRejected {
      return MachineStatus(state: .revoked, text: ClientPolicy.machineRevoked, command: nil)
    }
    if client.connected {
      return MachineStatus(state: .connected, text: displayName, command: nil)
    }
    if client.connectionText == ActiveProfile.values.connectingText {
      return MachineStatus(
        state: .connecting, text: ActiveProfile.values.connectingText, command: nil)
    }
    // Another engine at the address is not the paired one; the client keeps trying.
    let text =
      client.connectionText == EngineVerification.notYourMacText
      ? ClientPolicy.machineNotPairedEngine : ClientPolicy.machineUnreachable
    return MachineStatus(state: .notReachable, text: text, command: nil)
  }

  /// The name the person gave the machine; what the machine calls itself is only a hint.
  public var displayName: String { machine.name }
}
