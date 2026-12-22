import Foundation
import Network
import SoyehtProtocol

/// Whether a link in a remote machine's text opens on this computer (contract 22, section 7, rule
/// 5): the rows of `contracts/vectors/own-address.json`, which the desktop client passes too. It
/// opens only when it is known to lead somewhere else: a web address whose host is read and is not
/// the machine's own, or a `mailto:` address. The host is read the way a browser reads it (the
/// WHATWG URL rules), so a link cannot look like another host than the one a browser would open:
/// the host is what is after the last `@` and before the first `/`, `\`, `?` or `#`, percent-decoded,
/// mapped by IDNA to the ASCII name a browser asks for, without trailing dots; an IPv4 address may
/// be short, decimal, hexadecimal or octal.
enum MachineAddress {
  /// Why a link is not opened.
  enum Refusal: Equatable {
    /// It names the machine itself, which is not this computer.
    case own
    /// It is no web or mail address the rules can check.
    case notOpened

    var text: String {
      switch self {
      case .own: ClientPolicy.machineLocalAddress
      case .notOpened: ClientPolicy.machineLinkNotOpened
      }
    }
  }

  /// `nil` when the address opens on this computer.
  static func refusal(of text: String) -> Refusal? {
    let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
    guard let colon = trimmed.firstIndex(of: ":") else { return .notOpened }
    switch trimmed[..<colon].lowercased() {
    case "mailto": return nil
    case "http", "https", "ws", "wss":
      guard let own = namesTheMachine(trimmed[trimmed.index(after: colon)...]) else {
        return .notOpened
      }
      return own ? .own : nil
    default: return .notOpened
    }
  }

  /// Whether the host of a web address, given what follows its scheme, is the machine's own;
  /// `nil` when the rules reject it.
  private static func namesTheMachine(_ rest: Substring) -> Bool? {
    let authority = rest.drop { "/\\".contains($0) }.prefix { !"/\\?#".contains($0) }
    let host = authority.split(separator: "@", omittingEmptySubsequences: false).last ?? ""
    if host.hasPrefix("[") {
      guard let end = host.firstIndex(of: "]"), isPort(host[host.index(after: end)...]) else {
        return nil
      }
      return isOwnV6(String(host[..<end].dropFirst()))
    }
    let name = host.prefix { $0 != ":" }
    guard isPort(host.dropFirst(name.count)) else { return nil }
    return isOwnName(name.removingPercentEncoding ?? String(name))
  }

  /// Nothing, or a colon and a port that may be left out.
  private static func isPort(_ text: Substring) -> Bool {
    guard text.first == ":" else { return text.isEmpty }
    let port = text.dropFirst()
    return port.isEmpty || (port.allSatisfy(isDigit) && UInt16(port) != nil)
  }

  private static func isOwnName(_ decoded: String) -> Bool? {
    guard var name = asciiName(decoded) else { return nil }
    while name.hasSuffix(".") { name.removeLast() }
    guard !name.isEmpty else { return nil }
    if name == "localhost" || name.hasSuffix(".localhost") { return true }
    let parts = name.split(separator: ".", omittingEmptySubsequences: false).map(String.init)
    // A host that ends in a number is an IPv4 address, or nothing at all.
    guard let last = parts.last, isNumeric(last) else { return false }
    return ipv4(parts).map(isOwnV4)
  }

  /// The name after the IDNA mapping of the system, which drops and maps characters that other
  /// foldings keep (a soft hyphen, an ideographic full stop). `nil` when a character is left that no
  /// host may hold: a name the mapping refuses, or that a system does not map, comes back
  /// percent-encoded.
  private static func asciiName(_ decoded: String) -> String? {
    guard !decoded.unicodeScalars.contains(where: isForbidden) else { return nil }
    var components = URLComponents()
    components.host = decoded
    guard let name = components.encodedHost?.lowercased(),
      name.unicodeScalars.allSatisfy({ $0.isASCII && !isForbidden($0) })
    else { return nil }
    return name
  }

  /// The characters no host may hold (the forbidden domain code points of the URL rules).
  private static func isForbidden(_ scalar: Unicode.Scalar) -> Bool {
    scalar.value <= 0x20 || scalar.value == 0x7F || "#%/:<>?@[\\]^|".unicodeScalars.contains(scalar)
  }

  private static func isDigit(_ character: Character) -> Bool { ("0"..."9").contains(character) }

  /// Whether a label is written as a number, however large.
  private static func isNumeric(_ label: String) -> Bool {
    label.allSatisfy(isDigit)
      || (label.hasPrefix("0x") && label.dropFirst(2).allSatisfy(\.isHexDigit))
  }

  /// An IPv4 address in the forms a browser reads: one to four parts, each decimal, `0x` hexadecimal
  /// or `0` octal, the last one filling the bytes that are left.
  private static func ipv4(_ parts: [String]) -> UInt32? {
    guard (1...4).contains(parts.count) else { return nil }
    let numbers = parts.compactMap(number)
    guard numbers.count == parts.count, numbers.dropLast().allSatisfy({ $0 < 256 }),
      let last = numbers.last, last < (UInt64(1) << (8 * UInt64(5 - parts.count)))
    else { return nil }
    let head = numbers.dropLast().enumerated().reduce(UInt64(0)) { sum, part in
      sum | part.element << (8 * UInt64(3 - part.offset))
    }
    return UInt32(head | last)
  }

  private static func number(_ part: String) -> UInt64? {
    // `UInt64` also takes a sign, which is no part of an address.
    guard !part.isEmpty, isNumeric(part) else { return nil }
    if part.hasPrefix("0x") { return part.count == 2 ? 0 : UInt64(part.dropFirst(2), radix: 16) }
    if part.count > 1, part.hasPrefix("0") { return UInt64(part.dropFirst(), radix: 8) }
    return UInt64(part)
  }

  /// `127.0.0.0/8`, `0.0.0.0/8` and the link-local `169.254.0.0/16`.
  private static func isOwnV4(_ address: UInt32) -> Bool {
    let top = address >> 24
    return top == 127 || top == 0 || address >> 16 == 0xA9FE
  }

  /// `::`, `::1`, `fe80::/10` and an address of those carried in IPv6.
  /// `nil` for text that is no address, or that names a zone.
  private static func isOwnV6(_ text: String) -> Bool? {
    guard !text.contains("%"), let ip = IPv6Address(text) else { return nil }
    let bytes = Array(ip.rawValue)
    if bytes.prefix(10).allSatisfy({ $0 == 0 }), bytes[10] == 0xff, bytes[11] == 0xff {
      return isOwnV4(bytes[12...15].reduce(UInt32(0)) { $0 << 8 | UInt32($1) })
    }
    return ip == .any || ip == .loopback || (bytes[0] == 0xfe && bytes[1] & 0xc0 == 0x80)
  }
}
