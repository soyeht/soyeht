import Foundation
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
  /// The paired engine refused the signed `hello` as `unauthorized`: this computer's device is no
  /// longer on its list.
  var deviceRevoked = false
  /// A dial or a connection has ended: until then the client is still making its first one.
  var hasEnded = false
  /// A dial is under way, or the person asked for one that is about to start.
  var dialling = false
  /// The account the engine runs under, as the engine named it in `welcome`.
  public internal(set) var user: String?
  /// The system the engine said it runs on in `welcome`; `nil` while it has not said.
  public internal(set) var system: MachineSystem?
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

  /// The requests only the signed app of a Mac may make (trusting a folder, opening or deciding a
  /// pairing, revoking a device, a pane's experiment): the Mac's engine refuses them to a client
  /// that arrived through `soyeht connect` (contract 22, sections 3 and 7).
  static let signedAppOnly: Set<RequestMethod> = [
    .projectTrustSet, .devicePairStart, .devicePairDecide, .deviceRevoke, .paneExperimentSet,
    .paneExperimentDelete, .paneExperimentExport,
  ]

  /// The words of a refusal of `method`: the client's own when the engine is a Mac reached by
  /// `ssh` and the request is one only its signed app may make, the engine's own otherwise (a
  /// role refused on a Linux machine, on a paired Mac, or of any other request is not that).
  func shownRefusal(_ error: Error, of method: RequestMethod, over route: EngineRouteKind) -> Error
  {
    guard route == .ssh, system == .macos, Self.signedAppOnly.contains(method),
      case ClientFailure.remote(let kind, _, let retry) = error,
      kind == ErrorKind.forbidden_role.rawValue
    else { return error }
    return ClientFailure.remote(kind, ClientPolicy.machineSignedAppOnly, retryAfterSec: retry)
  }

  /// Whether an address is the machine's own (a loopback address or `localhost`): a link to it,
  /// in the text of a remote machine, points at that machine and not at this computer.
  public static func isMachineLocal(_ url: URL) -> Bool {
    MachineAddress.isOwn(url.absoluteString)
  }
}
