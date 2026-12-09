import Foundation
import SoyehtProtocol

/// Numbers the messages one side sends in a session, from 1.
public struct WatchSequencer: Sendable {
  private var last = 0

  public init() {}

  public mutating func next() -> Int {
    last += 1
    return last
  }
}

/// What a side takes of the other's messages (contract 21 section 4): those of the session it
/// started or joined, and of the kinds whose latest word wins only the ones newer than the newest
/// applied, so a message that arrives late does not undo one that arrived before it.
public struct WatchInbound: Sendable {
  public private(set) var session: String?
  private var newest = 0

  public init(session: String? = nil) { self.session = session }

  /// A new session: nothing of the old one is taken any more.
  public mutating func begin(_ session: String) {
    self.session = session
    newest = 0
  }

  public mutating func end() { session = nil }

  /// Whether `message` of `envelope` is to be applied.
  public mutating func admit(_ envelope: WatchEnvelope, _ message: WatchMessage) -> Bool {
    guard envelope.session == session else { return false }
    guard message.isLatestWins, let sequence = envelope.sequence else { return true }
    guard sequence > newest else { return false }
    newest = sequence
    return true
  }
}

/// The last `capacity` keys seen: a message that names itself with a key is applied once, and
/// asked for again (the sender did not hear the answer) it is answered and not applied.
public struct WatchRecentKeys: Sendable {
  private var keys: [String] = []
  private let capacity: Int

  public init(capacity: Int = ClientPolicy.watchPromptsRemembered) { self.capacity = capacity }

  /// True the first time `key` is offered.
  public mutating func insert(_ key: String) -> Bool {
    guard !keys.contains(key) else { return false }
    keys.append(key)
    if keys.count > capacity { keys.removeFirst() }
    return true
  }

  /// Forgets `key`: the message it named did not succeed, and its repeat is to be tried.
  public mutating func remove(_ key: String) { keys.removeAll { $0 == key } }
}
