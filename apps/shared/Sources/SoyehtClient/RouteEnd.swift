import Foundation
import SoyehtProtocol

/// Why a route to a remote machine ended, one reason for every end (contract 22, section 4.5).
public enum RouteEndReason: Sendable, CaseIterable {
  /// The route was live and ended: the machine is shown as not reachable.
  case ended
  case unreachable
  case needsLogin
  case hostKey
  case sshUnusable
  case notInstalled
  case notRegistered
  case notStarted
  case refused
  case failed
  case version
  case notSoyeht
  /// A paired machine's address is on the tailnet and this computer has no tailnet address.
  case noTailnet
  /// What answered at a paired machine's address could not prove it is the engine paired with.
  case notPairedEngine
  /// This device holds as many connections to the paired machine as it may: dialled again, because
  /// the limit passes when one of them ends.
  case connectionLimit
  /// The paired machine no longer accepts this computer: the person pairs again.
  case revoked

  /// Only a lost line, a missing tailnet and an engine that is not the paired one are dialled
  /// again by a timer; every other reason waits for the person, who has a "Try again" action (a
  /// revoked access is paired again). So a machine whose services are not registered is asked to
  /// start them once, not at every wait.
  public var retriedByTimer: Bool {
    [.ended, .unreachable, .noTailnet, .notPairedEngine, .connectionLimit].contains(self)
  }

  /// The words the person sees; `ended` has none of its own, the machine is shown as not reachable.
  public var text: String {
    switch self {
    case .ended, .unreachable: ClientPolicy.machineUnreachable
    case .needsLogin: ClientPolicy.machineNeedsLogin
    case .hostKey: ClientPolicy.machineHostKey
    case .sshUnusable: ClientPolicy.machineSshUnusable
    case .notInstalled: ClientPolicy.machineNotInstalled
    case .notRegistered: ClientPolicy.machineNotRegistered
    case .notStarted: ClientPolicy.machineNotStarted
    case .refused: ClientPolicy.machineRefused
    case .failed: ClientPolicy.machineFailed
    case .version: ClientPolicy.machineVersion
    case .notSoyeht: ClientPolicy.machineNotSoyeht
    case .noTailnet: ClientPolicy.machineNoTailnet
    case .notPairedEngine: ClientPolicy.machineNotPairedEngine
    case .connectionLimit: ClientPolicy.deviceConnectionLimit
    case .revoked: ClientPolicy.machineRevoked
    }
  }

  /// The command the person runs once, beside the words: the command of the target for a sign-in
  /// or a host key, the one that registers the services for a machine that has none.
  public func command(for target: SSHTarget) -> String? {
    switch self {
    case .needsLogin, .hostKey: target.command
    case .notRegistered: ClientPolicy.machineNotRegisteredCommand
    default: nil
    }
  }
}

/// What the client knows when an `ssh` route ends: the exit status of `ssh` (which is the remote
/// command's when `ssh` itself worked; `nil` when the client ended it or a signal did), what `ssh`
/// wrote to standard error before the greeting, and whether the greeting had been read.
struct RouteOutcome: Sendable, Equatable {
  var afterGreeting: Bool
  /// False when `ssh` is missing or could not start.
  var spawned: Bool
  var status: Int32?
  var standardError: String

  /// What a text on standard error means when `ssh` itself failed (status 255), in the order tried.
  static let standardErrorRules: [(holds: [String], reason: RouteEndReason)] = [
    (["Bad configuration option", "Bad owner or permissions"], .sshUnusable),
    (["Host key verification failed", "REMOTE HOST IDENTIFICATION HAS CHANGED"], .hostKey),
    (["Permission denied", "Too many authentication failures"], .needsLogin),
  ]

  /// The rows of the contract's table, tried from the top; the first that matches wins.
  var reason: RouteEndReason {
    if !spawned { return .sshUnusable }
    if afterGreeting { return .ended }
    switch status {
    case 127, 126: return .notInstalled
    case 5: return .notRegistered
    case 6, 3: return .notStarted
    case 4: return .refused
    case 1: return .failed
    case 255:
      for rule in Self.standardErrorRules
      where rule.holds.contains(where: standardError.contains) {
        return rule.reason
      }
      return .unreachable
    case nil: return .unreachable
    default: return .notSoyeht
    }
  }

  /// The kind of the bridge's own log line, which the bridge writes to standard error when it
  /// fails: the one thing `machineFailed` adds to its words.
  var bridgeKind: String? {
    for line in standardError.split(separator: "\n").reversed() {
      do {
        let object = try JSONDecoder().decode(JsonValue.self, from: Data(line.utf8))
        if object["event"].string == "cli.connect_failed" { return object["kind"].string }
      } catch {
        // A line that is not a log line is what `ssh` or the login said.
      }
    }
    return nil
  }
}
