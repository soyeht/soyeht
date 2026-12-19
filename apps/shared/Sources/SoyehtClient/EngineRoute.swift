import Foundation
import SoyehtProtocol

/// How the client reaches its engine (contract 22, section 3).
public enum EngineRouteKind: Sendable, Equatable {
  /// The local endpoint of this computer's own account.
  case local
  /// The system's `ssh` running `soyeht connect` on the machine (Mac, Windows and Linux only).
  case ssh
  /// The engine's WebSocket on the tailnet, as a paired device.
  case paired
}

/// What the owner of a client says of an engine id the engine claimed in `auth.challenge`.
public enum EngineAdmission: Sendable, Equatable {
  case admitted
  /// A saved machine answered with another engine id than the one first recorded.
  case changed
  /// The id is the one of the local engine or of another saved machine.
  case sameEngine
}

/// An engine id that cannot be used, and nothing else is sent to that connection.
public enum EngineProblem: Sendable, Equatable {
  case changed(engineId: String)
  case sameEngine
}

/// How a remote machine is reached by `ssh`: the target, and what starts the program.
struct SSHBridge: Sendable {
  let target: SSHTarget
  let launcher: any ProgramLauncher
}

/// What decides whether a connection may go on after the engine said who it is. It runs on the
/// engine id the connection claims, before anything is sent.
public typealias EngineGate = @MainActor (_ engineId: String) -> EngineAdmission
