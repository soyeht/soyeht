import Foundation
import Network
import SoyehtProtocol

/// What a client knows of the machine it is the window of, when that machine is not its own
/// computer's engine (contract 22). A client of the local engine, and a phone's client of its
/// Mac, hold none: `scope` is `nil`.
public struct RemoteMachineState: Sendable, Equatable {
  /// The id of the saved machine, the key of everything kept for it (never an id the engine
  /// claimed). `nil` for the client's own engine.
  public internal(set) var scope: String?
  /// How the last connection to this machine ended, when it was a paired route's end.
  public internal(set) var lastEnd: RouteEndReason?
  /// The account the engine runs under, as the engine named it in `welcome`.
  public internal(set) var user: String?
  /// What `engine.status` last said of the logout; `nil` when the engine did not say.
  public internal(set) var keepsRunningAfterLogout: Bool?

  public init(scope: String? = nil) { self.scope = scope }

  /// This engine belongs to another machine: what it says is shown, never obeyed, and a path,
  /// an address or a web pane of it is that machine's own (section 7).
  public var isRemote: Bool { scope != nil }

  /// What to tell the person when the machine stops its programs at the logout, with the command
  /// an administrator runs there. `nil` while it is not known to.
  public var lingerWarning: (text: String, command: String)? {
    guard isRemote, keepsRunningAfterLogout == false else { return nil }
    return (ClientPolicy.machineLingerWarning, ClientPolicy.lingerCommand(for: user))
  }

  /// The words of a refusal that a remote engine gives for what only the signed app may do.
  static func shownRefusal(_ error: Error) -> Error {
    guard case ClientFailure.remote(let kind, _, let retry) = error,
      kind == ErrorKind.forbidden_role.rawValue
    else { return error }
    return ClientFailure.remote(kind, ClientPolicy.machineSignedAppOnly, retryAfterSec: retry)
  }

  /// Whether an address is the machine's own (a loopback address or `localhost`): a link to it,
  /// in the text of a remote machine, points at that machine and not at this computer.
  public static func isMachineLocal(_ url: URL) -> Bool {
    guard var host = url.host(percentEncoded: false)?.lowercased() else { return false }
    // The trailing dot of an absolute name names the same host.
    if host.hasSuffix(".") { host.removeLast() }
    if host == "localhost" || host.hasSuffix(".localhost") { return true }
    if let ip = IPv6Address(host) {
      // `::1`, and an IPv4 address written in IPv6 (`::ffff:127.0.0.1`): the address it holds.
      let bytes = Array(ip.rawValue)
      let mapped = bytes.prefix(10).allSatisfy { $0 == 0 } && bytes[10...11] == [0xff, 0xff]
      return ip == IPv6Address.loopback || (mapped && isMachineLocal(address: bytes[12...15]))
    }
    return IPv4Address(host).map { isMachineLocal(address: Array($0.rawValue)[...]) } ?? false
  }

  /// `127.0.0.0/8` and the unspecified address.
  private static func isMachineLocal(address: ArraySlice<UInt8>) -> Bool {
    address.first == 127 || address.allSatisfy { $0 == 0 }
  }
}
