import Foundation
import SoyehtProtocol

/// Why a message of the watch relay was refused (contract 21).
public enum WatchRelayError: Error, Equatable, Sendable {
  /// Not the shape of a message: a missing or mistyped key, a payload that is not JSON of the
  /// kind's shape, or a value past a limit.
  case malformed(String)
  /// The encoded message is past `watchMessageBytes`.
  case tooLarge(Int)
  /// The sender speaks no version the receiver does.
  case unsupportedVersion
  /// A kind this version does not know: a later version added it, and it is ignored.
  case unknownKind(String)
}

/// One message of the relay as the two apps pass it, before it is turned into the dictionary that
/// the system's link takes (contract 21 section 2). The fields are the kind's JSON object, and the
/// body is raw bytes for the kinds that carry audio.
public struct WatchEnvelope: Equatable, Sendable {
  /// The keys of the dictionary: version, kind, session, sequence, fields and body.
  public static let keys = (
    version: "v", kind: "k", session: "e", sequence: "s", fields: "j", body: "b"
  )

  /// The session the application context's copy of `workspaces` is made in: no `hello` has made
  /// it, and a watch reads it before one (contract 21 section 1).
  public static let contextSession = "context"

  public var version: Int
  public var kind: String
  /// The session the sender chose in its `hello`; a message of another one is dropped.
  public var session: String
  /// The place of the message in its sender's stream; nil for the kinds that are not ordered.
  public var sequence: Int?
  public var fields: Data
  public var body: Data?

  public init(
    version: Int = ClientPolicy.watchVersion, kind: String, session: String, sequence: Int? = nil,
    fields: Data = Data("{}".utf8), body: Data? = nil
  ) {
    self.version = version
    self.kind = kind
    self.session = session
    self.sequence = sequence
    self.fields = fields
    self.body = body
  }

  /// What the message weighs against `watchMessageBytes`: the bytes of every key and value.
  public var encodedBytes: Int {
    var bytes = 0
    func add(_ key: String, _ size: Int) { bytes += key.utf8.count + size }
    add(Self.keys.version, 8)
    add(Self.keys.kind, kind.utf8.count)
    add(Self.keys.session, session.utf8.count)
    if sequence != nil { add(Self.keys.sequence, 8) }
    add(Self.keys.fields, fields.count)
    if let body { add(Self.keys.body, body.count) }
    return bytes
  }

  /// The dictionary a property-list link carries. Throws when it is past the message limit.
  public func dictionary() throws -> [String: Any] {
    guard session.unicodeScalars.count <= ClientPolicy.watchSessionChars else {
      throw WatchRelayError.malformed("e too long")
    }
    guard encodedBytes <= ClientPolicy.watchMessageBytes else {
      throw WatchRelayError.tooLarge(encodedBytes)
    }
    var dictionary: [String: Any] = [
      Self.keys.version: version, Self.keys.kind: kind, Self.keys.session: session,
      Self.keys.fields: fields,
    ]
    if let sequence { dictionary[Self.keys.sequence] = sequence }
    if let body { dictionary[Self.keys.body] = body }
    return dictionary
  }

  /// The message a dictionary holds. Keys it does not know are ignored (a later version may add
  /// some); a key it needs, of the wrong type or out of range, is `malformed`.
  public init(dictionary: [String: Any]) throws {
    func need<Value>(_ key: String, as _: Value.Type) throws -> Value {
      guard let value = dictionary[key] as? Value else {
        throw WatchRelayError.malformed("missing or mistyped \(key)")
      }
      return value
    }
    let version = try Self.integer(dictionary[Self.keys.version], "v")
    let sequence = try dictionary[Self.keys.sequence].map { try Self.integer($0, "s") }
    let body = dictionary[Self.keys.body]
    if body != nil, !(body is Data) { throw WatchRelayError.malformed("mistyped b") }
    self.init(
      version: version, kind: try need(Self.keys.kind, as: String.self),
      session: try need(Self.keys.session, as: String.self), sequence: sequence,
      fields: try need(Self.keys.fields, as: Data.self), body: body as? Data)
    guard session.unicodeScalars.count <= ClientPolicy.watchSessionChars else {
      throw WatchRelayError.malformed("e too long")
    }
    guard encodedBytes <= ClientPolicy.watchMessageBytes else {
      throw WatchRelayError.tooLarge(encodedBytes)
    }
    do {
      guard try JSONSerialization.jsonObject(with: fields) is [String: Any] else {
        throw WatchRelayError.malformed("j is not a JSON object")
      }
    } catch let error as WatchRelayError {
      throw error
    } catch {
      throw WatchRelayError.malformed("j is not JSON")
    }
  }
}

extension WatchEnvelope {
  /// An integer of a property list: a boolean is a number to the system's bridge and is not one
  /// here.
  fileprivate static func integer(_ value: Any?, _ key: String) throws -> Int {
    guard let raw = value, let number = raw as? NSNumber,
      CFGetTypeID(number) != CFBooleanGetTypeID(), let integer = raw as? Int
    else { throw WatchRelayError.malformed("missing or mistyped \(key)") }
    return integer
  }
}

/// Which version two sides speak (contract 21 section 3). Each states the range it speaks; they
/// speak the highest version in both, and nothing when the ranges do not meet.
public enum WatchVersion {
  public static let ours = ClientPolicy.watchMinVersion...ClientPolicy.watchVersion

  public static func agreed(_ ours: ClosedRange<Int>, _ theirs: ClosedRange<Int>) -> Int? {
    let highest = min(ours.upperBound, theirs.upperBound)
    return highest >= max(ours.lowerBound, theirs.lowerBound) ? highest : nil
  }

  /// A range from the two numbers a `hello` states; nil when they are not a range.
  public static func range(minimum: Int, maximum: Int) -> ClosedRange<Int>? {
    minimum >= 1 && minimum <= maximum ? minimum...maximum : nil
  }
}
