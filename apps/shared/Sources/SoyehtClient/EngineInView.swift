/// What a window may say of the engine it shows while there is no pane to draw, and in the setup
/// part of Preferences (contract 22, section 7, rule 7). It names the computer the words are about:
/// what this computer offers to start its own engine is never shown for another machine. The desktop
/// client's `soyeht_client::machines::EngineInView` follows the same rule;
/// `contracts/vectors/engine-in-view.json` checks both.
public enum EngineInView: Sendable, Equatable {
  /// This computer's engine does not answer: its readiness checklist, with the way to start it and
  /// to copy this computer's diagnostics.
  case thisComputerDown
  /// The saved machine in view is not connected, for whatever reason its status gives. The words
  /// are that machine's, and nothing opens there.
  case machineAway(name: String, status: MachineStatus)
  /// The engine answers, here or on a machine: a pane can be opened, and its own checklist is shown
  /// while something is missing there.
  case answers(needsSetup: Bool)

  /// `machine` is the saved machine in view; `nil` is this computer.
  static func of(
    machine: (name: String, status: MachineStatus)?, connected: Bool, setupComplete: Bool
  ) -> EngineInView {
    guard let machine else {
      return connected ? .answers(needsSetup: !setupComplete) : .thisComputerDown
    }
    guard machine.status.state == .connected, connected else {
      return .machineAway(name: machine.name, status: machine.status)
    }
    return .answers(needsSetup: !setupComplete)
  }

  /// One-line status of the engine in view, for Preferences. Only says "reconnecting" while the
  /// client is dialling or retrying.
  public var statusLine: String {
    switch self {
    case .answers: "Engine connected · ACP v1"
    case .thisComputerDown: "Engine reconnecting · ACP v1"
    case .machineAway(_, let status):
      switch status.state {
      case .connected: "Engine connected · ACP v1"
      case .connecting, .notReachable: "Engine reconnecting · ACP v1"
      case .needsPerson, .changed, .sameEngine, .revoked:
        status.isDialling ? "Engine reconnecting · ACP v1" : "Engine disconnected · ACP v1"
      }
    }
  }
}

extension MachineRegistry {
  /// The saved machine the window shows; `nil` while it shows this computer.
  public var machineInView: MachineHandle? {
    guard case .machine(let id) = selection else { return nil }
    return handles.first { $0.id == id }
  }

  public var engineInView: EngineInView {
    EngineInView.of(
      machine: machineInView.map { ($0.displayName, $0.status) }, connected: active.connected,
      setupComplete: active.readinessChecklist.complete)
  }
}
