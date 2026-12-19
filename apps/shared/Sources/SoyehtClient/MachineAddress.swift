import Foundation
import Network

/// Which web addresses name the machine an engine runs on (contract 22, section 7, rule 5): the
/// rows of `contracts/vectors/own-address.json`. The host is read the way a browser reads it (the
/// WHATWG URL rules), so a link cannot look like another host than the one a browser would open:
/// the host is what is after the last `@` and before the first `/`, `\`, `?` or `#`, percent-decoded,
/// folded to its compatibility form and lower case, without one trailing dot; an IPv4 address may
/// be short, decimal, hexadecimal or octal.
enum MachineAddress {
  private static let special = ["http", "https", "ws", "wss", "ftp"]

  static func isOwn(_ text: String) -> Bool {
    guard let host = host(of: text) else { return false }
    if host.hasPrefix("[") {
      return host.hasSuffix("]") && isOwnV6(String(host.dropFirst().dropLast()))
    }
    if host == "localhost" || host.hasSuffix(".localhost") { return true }
    return ipv4(host).map(isOwnV4) ?? false
  }

  /// The host of an address with an authority, ready to be compared; nil when it has none.
  private static func host(of text: String) -> String? {
    let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
    guard let colon = trimmed.firstIndex(of: ":") else { return nil }
    let scheme = trimmed[..<colon].lowercased()
    guard let first = scheme.first, first.isLetter,
      scheme.allSatisfy({ $0.isLetter || $0.isNumber || "+-.".contains($0) })
    else { return nil }
    var rest = trimmed[trimmed.index(after: colon)...]
    let slashes = special.contains(scheme) ? "/\\" : "/"
    if special.contains(scheme) {
      rest = rest.drop { slashes.contains($0) }
    } else {
      guard rest.hasPrefix("//") else { return nil }
      rest = rest.dropFirst(2)
    }
    let authority = rest.prefix { !"/\\?#".contains($0) }
    var host = authority.split(separator: "@", omittingEmptySubsequences: false).last ?? ""
    if !host.hasPrefix("[") {
      host = host.prefix { $0 != ":" }
    } else if let end = host.firstIndex(of: "]") {
      host = host[...end]
    }
    let decoded = String(host).removingPercentEncoding ?? String(host)
    var name = decoded.precomposedStringWithCompatibilityMapping.lowercased()
    if name.hasSuffix("."), !name.hasPrefix("[") { name.removeLast() }
    return name.isEmpty ? nil : name
  }

  /// An IPv4 address in the forms a browser reads: one to four parts, each decimal, `0x` hexadecimal
  /// or `0` octal, the last one filling the bytes that are left. Nil for a name.
  private static func ipv4(_ host: String) -> UInt32? {
    var parts = host.split(separator: ".", omittingEmptySubsequences: false).map(String.init)
    if parts.last == "", parts.count > 1 { parts.removeLast() }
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
    if part.lowercased().hasPrefix("0x") {
      return part.count == 2 ? 0 : UInt64(part.dropFirst(2), radix: 16)
    }
    if part.count > 1, part.hasPrefix("0") { return UInt64(part.dropFirst(), radix: 8) }
    return UInt64(part)
  }

  /// `127.0.0.0/8`, `0.0.0.0/8` and the link-local `169.254.0.0/16`.
  private static func isOwnV4(_ address: UInt32) -> Bool {
    let top = address >> 24
    return top == 127 || top == 0 || address >> 16 == 0xA9FE
  }

  /// `::`, `::1`, `fe80::/10` and an address of those carried in IPv6.
  private static func isOwnV6(_ text: String) -> Bool {
    guard let ip = IPv6Address(text) else { return false }
    let bytes = Array(ip.rawValue)
    if bytes.prefix(10).allSatisfy({ $0 == 0 }), bytes[10] == 0xff, bytes[11] == 0xff {
      return isOwnV4(bytes[12...15].reduce(UInt32(0)) { $0 << 8 | UInt32($1) })
    }
    return ip == .any || ip == .loopback || (bytes[0] == 0xfe && bytes[1] & 0xc0 == 0x80)
  }
}
