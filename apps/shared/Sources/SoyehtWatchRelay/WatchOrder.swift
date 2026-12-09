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
/// started or joined, and of the kinds whose latest word wins (each kind, and each workspace for
/// a state and a reply, has its own order) only the ones newer than the newest applied of that
/// kind, so a message that arrives late does not undo one that arrived before it. A face package
/// is named by its hash, so it is taken whatever session it carries.
public struct WatchInbound: Sendable {
  public private(set) var session: String?
  private var newest: [String: Int] = [:]

  public init(session: String? = nil) { self.session = session }

  /// A new session: nothing of the old one is taken any more.
  public mutating func begin(_ session: String) {
    self.session = session
    newest = [:]
  }

  public mutating func end() { session = nil }

  /// Whether `message` of `envelope` is to be applied.
  public mutating func admit(_ envelope: WatchEnvelope, _ message: WatchMessage) -> Bool {
    if case .face = message { return true }
    guard envelope.session == session else { return false }
    guard let key = message.orderKey, let sequence = envelope.sequence else { return true }
    guard sequence > newest[key, default: 0] else { return false }
    newest[key] = sequence
    return true
  }
}

/// The last `capacity` things remembered by a key: what a message that names itself with a key
/// did, so that asked for again (the sender did not hear the answer) it is answered the same and
/// not done twice.
public struct WatchRecent<Value: Sendable>: Sendable {
  private var keys: [String] = []
  private var values: [String: Value] = [:]
  private let capacity: Int

  public init(capacity: Int = ClientPolicy.watchPromptsRemembered) { self.capacity = capacity }

  public func value(for key: String) -> Value? { values[key] }

  /// Remembers `value` under `key`; the oldest key is forgotten past the capacity.
  public mutating func store(_ value: Value, for key: String) {
    if values.updateValue(value, forKey: key) == nil {
      keys.append(key)
      if keys.count > capacity { values[keys.removeFirst()] = nil }
    }
  }

  /// Forgets `key`: what it named did not succeed, and its repeat is to be tried.
  public mutating func remove(_ key: String) {
    keys.removeAll { $0 == key }
    values[key] = nil
  }

  /// Forgets `key`: the message it named did not succeed, and its repeat is to be tried.
  public mutating func remove(_ key: String) { keys.removeAll { $0 == key } }
}
