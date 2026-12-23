import Network
import SoyehtProtocol

/// The text a person types to add a machine reached by `ssh`, checked against the grammar of
/// contract 22, section 4.2: `[user@]host[:port]`, the host a name or a bracketed IPv6 address.
/// Anything outside it is no target and never reaches `ssh`. The cases are
/// `contracts/vectors/ssh-route.json`.
public struct SSHTarget: Sendable, Hashable {
  public let user: String?
  /// The host without the brackets of an IPv6 address.
  public let host: String
  public let port: Int?

  public init?(parsing text: String) {
    // Only ASCII is ever part of a target: a blank, a control character, a character that hides
    // text and a letter that only looks like an ASCII one are all outside it.
    guard !text.isEmpty, text.utf8.allSatisfy({ $0 > 0x20 && $0 < 0x7f }) else { return nil }
    var rest = Substring(text)
    var user: String?
    if let at = rest.firstIndex(of: "@") {
      let name = String(rest[..<at])
      guard Self.isUser(name) else { return nil }
      user = name
      rest = rest[rest.index(after: at)...]
    }
    let host: Substring
    var portText: Substring?
    if rest.first == "[" {
      guard let close = rest.firstIndex(of: "]") else { return nil }
      host = rest[rest.index(after: rest.startIndex)..<close]
      let after = rest[rest.index(after: close)...]
      if !after.isEmpty {
        guard after.first == ":" else { return nil }
        portText = after.dropFirst()
      }
      guard Self.isAddress(host) else { return nil }
    } else {
      let parts = rest.split(separator: ":", maxSplits: 1, omittingEmptySubsequences: false)
      host = parts[0]
      portText = parts.count > 1 ? parts[1] : nil
      guard Self.isName(host) else { return nil }
    }
    var port: Int?
    if let portText {
      guard !portText.isEmpty, portText.utf8.count <= 5, portText.utf8.allSatisfy(Self.isDigit),
        let number = Int(portText), (1...65535).contains(number)
      else { return nil }
      port = number
    }
    (self.user, self.host, self.port) = (user, String(host), port)
  }

  /// A user of the grammar: 1 to 64 of letters, digits, `.`, `_` and `-`, not starting with `-`.
  static func isUser(_ text: String) -> Bool {
    (1...64).contains(text.utf8.count) && text.utf8.first != UInt8(ascii: "-")
      && text.utf8.allSatisfy { Self.isWordByte($0) || $0 == UInt8(ascii: ".") }
  }

  private static func isName(_ text: Substring) -> Bool {
    guard (1...253).contains(text.utf8.count), let first = text.utf8.first,
      isDigit(first) || isLetter(first)
    else { return false }
    return text.utf8.allSatisfy { isWordByte($0) || $0 == UInt8(ascii: ".") }
  }

  /// An IPv6 address with an optional `%` and zone.
  private static func isAddress(_ text: Substring) -> Bool {
    let parts = text.split(separator: "%", maxSplits: 1, omittingEmptySubsequences: false)
    if parts.count > 1 {
      let zone = parts[1].utf8
      guard !zone.isEmpty, zone.allSatisfy({ isWordByte($0) || $0 == UInt8(ascii: ".") }) else {
        return false
      }
    }
    return IPv6Address(String(parts[0])) != nil
  }

  private static func isDigit(_ byte: UInt8) -> Bool { (0x30...0x39).contains(byte) }
  private static func isLetter(_ byte: UInt8) -> Bool {
    (0x41...0x5a).contains(byte) || (0x61...0x7a).contains(byte)
  }
  /// A letter, a digit, `_` or `-`.
  private static func isWordByte(_ byte: UInt8) -> Bool {
    isDigit(byte) || isLetter(byte) || byte == UInt8(ascii: "_") || byte == UInt8(ascii: "-")
  }

  /// What the person typed, written again: what a saved machine holds.
  public var text: String {
    let name = host.contains(":") ? "[\(host)]" : host
    return (user.map { "\($0)@" } ?? "") + name + (port.map { ":\($0)" } ?? "")
  }

  /// `user@host`, or `host`: what `ssh` takes after `--`.
  var destination: String { (user.map { "\($0)@" } ?? "") + host }

  /// The arguments after the program, in the order of the contract and with nothing else
  /// (section 4.3). The person's SSH configuration decides how the machine is reached and trusted;
  /// every option that would let it change what runs, or the bytes of the stream, is fixed here.
  public var arguments: [String] {
    var arguments = ["-T", "-e", "none"]
    let fixed = [
      "IgnoreUnknown=SessionType,StdinNull,ForkAfterAuthentication", "BatchMode=yes",
      "RemoteCommand=none", "SessionType=default", "StdinNull=no", "ForkAfterAuthentication=no",
      "ControlPath=none", "ClearAllForwardings=yes", "ForwardAgent=no", "ForwardX11=no",
      "PermitLocalCommand=no", "LogLevel=ERROR",
      "ConnectTimeout=\(ClientPolicy.remoteSshConnectSeconds)",
      "ServerAliveInterval=\(ClientPolicy.remoteSshAliveSeconds)",
      "ServerAliveCountMax=\(ClientPolicy.remoteSshAliveMisses)",
    ]
    for option in fixed { arguments += ["-o", option] }
    if let port { arguments += ["-p", String(port)] }
    return arguments + ["--", destination, ClientPolicy.remoteBridgeCommand]
  }

  /// What the person runs once in a terminal to sign in or to check a host key. The port is an
  /// option there too: `ssh ana@gpu-box:2222` would name a host that does not exist.
  public var command: String {
    (["ssh"] + (port.map { ["-p", String($0)] } ?? []) + [destination]).joined(separator: " ")
  }
}

extension ClientPolicy {
  /// The command that makes the engine's account keep its programs after the last logout
  /// (contract 22, section 6). It names `user` only when that is a user of the target grammar:
  /// the person pastes it into a shell that runs it as root.
  static func lingerCommand(for user: String?) -> String {
    guard let user, SSHTarget.isUser(user) else { return machineLingerCommand }
    return "\(machineLingerCommandFor) \(user)"
  }
}

/// A target is kept as the text of the grammar and read back through it, so a file that holds
/// anything else is no target: the structure is not decoded field by field, which would skip the
/// grammar and put the text of a file into the command `ssh` or the person runs.
extension SSHTarget: Codable {
  public init(from decoder: any Decoder) throws {
    let text = try decoder.singleValueContainer().decode(String.self)
    guard let target = SSHTarget(parsing: text) else {
      throw DecodingError.dataCorrupted(
        .init(codingPath: decoder.codingPath, debugDescription: "not a target of the grammar"))
    }
    self = target
  }

  public func encode(to encoder: any Encoder) throws {
    var container = encoder.singleValueContainer()
    try container.encode(text)
  }
}
