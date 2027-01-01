import Foundation
import SoyehtProtocol

/// Finds the greeting of `soyeht connect` in what an `ssh` route writes first (contract 22,
/// section 4.4). Everything before it is what a login printed and is dropped; every byte after its
/// line feed is a frame. The cases are `contracts/vectors/ssh-route.json`.
struct BridgeGreetingReader: Sendable {
  enum Reading: Equatable, Sendable {
    case waiting
    /// The greeting was read; `frames` is what followed its line, as much as has arrived.
    case bridge(frames: Data)
    /// A bridge of a later version: this client is the older one.
    case version
    /// More than `bridgePreambleBytes` before any greeting.
    case notSoyeht
  }

  private var line = Data()
  /// The bytes of the lines dropped, each with its line feed.
  private var preamble = 0
  private var decided: Reading?
  private static let greeting = Data(ClientPolicy.remoteBridgeGreeting.utf8)
  private static let prefix = Data("soyeht-connect ".utf8)

  /// Takes the next bytes read from the route. A reading other than `waiting` is final.
  mutating func read(_ bytes: Data) -> Reading {
    if let decided { return decided }
    var offset = bytes.startIndex
    while offset < bytes.endIndex {
      guard let feed = bytes[offset...].firstIndex(of: 0x0a) else {
        line.append(bytes[offset...])
        // A line that never ends is given up on at the bound once too long to be a greeting.
        return line.count > 64 && preamble + line.count > ClientPolicy.capsBridgePreambleBytes
          ? finish(.notSoyeht) : .waiting
      }
      line.append(bytes[offset..<feed])
      let rest = bytes[(feed + 1)...]
      let wholeLine = line.last == 0x0d ? line.dropLast() : line[...]
      if Data(wholeLine) == Self.greeting { return finish(.bridge(frames: Data(rest))) }
      if Self.isLaterVersion(Data(wholeLine)) { return finish(.version) }
      preamble += line.count + 1
      line.removeAll(keepingCapacity: true)
      if preamble > ClientPolicy.capsBridgePreambleBytes { return finish(.notSoyeht) }
      offset = feed + 1
    }
    return .waiting
  }

  private mutating func finish(_ reading: Reading) -> Reading {
    decided = reading
    return reading
  }

  /// `soyeht-connect ` and a number other than 1, written as the bridge writes it: digits with no
  /// leading zero. (The line that is the greeting itself is told apart before this.)
  private static func isLaterVersion(_ line: Data) -> Bool {
    guard line.starts(with: prefix) else { return false }
    let number = line.dropFirst(prefix.count)
    guard let first = number.first, number.allSatisfy({ (0x30...0x39).contains($0) }),
      first != 0x30 || number.count == 1
    else { return false }
    return true
  }
}
