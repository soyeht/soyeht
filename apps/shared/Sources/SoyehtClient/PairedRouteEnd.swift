import Foundation
import Network
import SoyehtProtocol

/// How a connection to a paired machine ended, in the terms every client has (contract 22,
/// section 5). The cases are `contracts/vectors/paired-route.json`.
enum PairedRouteCause: CaseIterable, Sendable {
  case connectionLost
  case engineNotProved
  case engineSentNoProof
  case unauthorized
  case connectionLimitReached
  case engineIdentityChanged
  case savedAccessCannotCheck
  case protocolVersionUnsupported
  case protocolVersionGreeted

  /// The name the vector gives the cause: the error code for a refusal of the engine's.
  var name: String {
    switch self {
    case .connectionLost: "connection_lost"
    case .engineNotProved: "engine_not_proved"
    case .engineSentNoProof: EngineVerification.noProof
    case .unauthorized: ErrorKind.unauthorized.rawValue
    case .connectionLimitReached: ErrorKind.connection_limit_reached.rawValue
    case .engineIdentityChanged: ErrorKind.engine_identity_changed.rawValue
    case .savedAccessCannotCheck: "saved_access_cannot_check"
    case .protocolVersionUnsupported: ErrorKind.protocol_version_unsupported.rawValue
    case .protocolVersionGreeted: "protocol_version_greeted"
    }
  }
}

/// What the person is told when the route to a paired machine ends, and which ends are dialled
/// again by a timer (`RouteEndReason.retriedByTimer`).
enum PairedRouteEnd {
  static func reason(for cause: PairedRouteCause) -> RouteEndReason {
    switch cause {
    case .connectionLost: .ended
    case .engineNotProved, .engineSentNoProof, .engineIdentityChanged: .notPairedEngine
    case .unauthorized, .savedAccessCannotCheck: .revoked
    case .connectionLimitReached: .connectionLimit
    case .protocolVersionUnsupported, .protocolVersionGreeted: .version
    }
  }

  /// The reason a connection to the machine at `address` ended with `error`, or nil when the end
  /// is not one of the paired route's (the caller shows the failure as it is). `wasUp` says the
  /// connection had been welcomed: an end before that is a failed dial, whatever error the system
  /// gave. A saved access that names no address cannot check anything.
  static func reason(of error: Error, wasUp: Bool, address: URL) -> RouteEndReason? {
    guard let host = address.host(percentEncoded: false), !host.isEmpty else {
      return reason(for: .savedAccessCannotCheck)
    }
    let cause: PairedRouteCause?
    switch error {
    case ClientFailure.remote(let kind, _, _): cause = Self.cause(ofRemote: kind)
    case ClientFailure.unsupportedProtocolVersion: cause = .protocolVersionGreeted
    case ClientFailure.disconnected, ClientFailure.timeout: cause = .connectionLost
    case is ClientFailure: cause = nil
    // A dial that fails fast is the system's own error (`URLError`: refused, unreachable, no
    // route), not a `ClientFailure`.
    default: cause = .connectionLost
    }
    guard !wasUp, cause == .connectionLost else { return cause.map(reason(for:)) }
    return dialReason(engine: host, source: source(towards: host))
  }

  private static func cause(ofRemote kind: String) -> PairedRouteCause? {
    switch kind {
    case EngineVerification.notYourMac: .engineNotProved
    case EngineVerification.noProof: .engineSentNoProof
    case ErrorKind.unauthorized.rawValue: .unauthorized
    case ErrorKind.connection_limit_reached.rawValue: .connectionLimitReached
    case ErrorKind.engine_identity_changed.rawValue: .engineIdentityChanged
    case ClientFailure.pairAgain: .savedAccessCannotCheck
    case ErrorKind.protocol_version_unsupported.rawValue: .protocolVersionUnsupported
    default: nil
    }
  }

  /// Why a dial to `engine` failed: no tailnet when the engine is on the tailnet and this
  /// computer's way to it starts from no tailnet address (`source`, nil when there is no way).
  static func dialReason(engine: String, source: String?) -> RouteEndReason {
    isTailnet(engine) && !(source.map(isTailnet) ?? false) ? .noTailnet : .unreachable
  }

  /// The tailnet's addresses: `100.64.0.0/10` and `fd7a:115c:a1e0::/48`.
  static func isTailnet(_ address: String) -> Bool {
    let host = address.trimmingCharacters(in: CharacterSet(charactersIn: "[]"))
    if let ip = IPv4Address(host) {
      let bytes = Array(ip.rawValue)
      return bytes[0] == 100 && (64...127).contains(bytes[1])
    }
    if let ip = IPv6Address(host) {
      return Array(ip.rawValue).prefix(6) == [0xfd, 0x7a, 0x11, 0x5c, 0xa1, 0xe0]
    }
    return false
  }

  /// The address of this computer the way to `host` starts from: the address a datagram socket
  /// connected to it reports, which sends nothing. Nil when the system has no way.
  static func source(towards host: String) -> String? {
    let host = host.trimmingCharacters(in: CharacterSet(charactersIn: "[]"))
    if let ip = IPv4Address(host) {
      var remote = sockaddr_in()
      remote.sin_len = UInt8(MemoryLayout<sockaddr_in>.size)
      remote.sin_family = sa_family_t(AF_INET)
      remote.sin_port = UInt16(discardPort).bigEndian
      remote.sin_addr = ip.rawValue.withUnsafeBytes {
        in_addr(s_addr: $0.loadUnaligned(as: UInt32.self))
      }
      return wayTo(remote, family: AF_INET).flatMap {
        IPv4Address(withUnsafeBytes(of: $0.sin_addr) { Data($0) })
      }.map { "\($0)" }
    }
    guard let ip = IPv6Address(host) else { return nil }
    var remote = sockaddr_in6()
    remote.sin6_len = UInt8(MemoryLayout<sockaddr_in6>.size)
    remote.sin6_family = sa_family_t(AF_INET6)
    remote.sin6_port = UInt16(discardPort).bigEndian
    remote.sin6_addr = ip.rawValue.withUnsafeBytes { $0.loadUnaligned(as: in6_addr.self) }
    return wayTo(remote, family: AF_INET6).flatMap {
      IPv6Address(withUnsafeBytes(of: $0.sin6_addr) { Data($0) })
    }.map { "\($0)" }
  }

  private static let discardPort: UInt16 = 9

  /// The local end of a datagram socket connected to `remote`, nil when it cannot be.
  private static func wayTo<Address>(_ remote: Address, family: Int32) -> Address? {
    let descriptor = socket(family, SOCK_DGRAM, 0)
    guard descriptor >= 0 else { return nil }
    defer { close(descriptor) }
    var remote = remote
    var local = remote
    var length = socklen_t(MemoryLayout<Address>.size)
    let found = withUnsafeMutablePointer(to: &remote) { remotePointer in
      remotePointer.withMemoryRebound(to: sockaddr.self, capacity: 1) {
        connect(descriptor, $0, length) == 0
      }
    }
    guard found else { return nil }
    let named = withUnsafeMutablePointer(to: &local) { localPointer in
      localPointer.withMemoryRebound(to: sockaddr.self, capacity: 1) {
        getsockname(descriptor, $0, &length) == 0
      }
    }
    return named ? local : nil
  }
}
