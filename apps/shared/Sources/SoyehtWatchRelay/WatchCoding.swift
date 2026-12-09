import Foundation
import SoyehtProtocol
import SoyehtVoice

/// The audio codecs of a sentence. `wav` is the 16-bit mono PCM file of `WaveAudio`; the watch
/// plays it and every phone can make it. A compressed codec is added to a later version's list
/// when a watch measures that it plays, and the phone sends one only when `hello` names it.
public enum WatchCodec {
  public static let wav = "wav"
  public static let supported = [wav]
}

extension WatchMessage {
  /// The kind the envelope names.
  public var kind: String {
    switch self {
    case .hello: "hello"
    case .select: "select"
    case .prompt: "prompt"
    case .stop: "stop"
    case .permissionAnswer: "permissionAnswer"
    case .faceRequest: "faceRequest"
    case .speechPlayed: "speechPlayed"
    case .ping: "ping"
    case .bye: "bye"
    case .welcome: "welcome"
    case .workspaces: "workspaces"
    case .state: "state"
    case .reply: "reply"
    case .sentence: "sentence"
    case .speechChunk: "speechChunk"
    case .speechStop: "speechStop"
    case .face: "face"
    case .ack: "ack"
    }
  }

  /// The kinds whose latest word wins: a receiver that has applied the one with the sequence `s`
  /// ignores a later arrival of an earlier one (contract 21 section 4).
  public var isLatestWins: Bool {
    switch self {
    case .select, .workspaces, .state, .reply: true
    default: false
    }
  }

  /// The envelope that carries the message, after the limits of its kind are checked.
  public func envelope(
    version: Int = ClientPolicy.watchVersion, session: String, sequence: Int? = nil
  ) throws -> WatchEnvelope {
    try validate()
    var body: Data?
    let fields: Data
    switch self {
    case .hello(let value): fields = try Self.encode(value)
    case .select(let value), .stop(let value): fields = try Self.encode(value)
    case .prompt(let value): fields = try Self.encode(value)
    case .permissionAnswer(let value): fields = try Self.encode(value)
    case .faceRequest(let value): fields = try Self.encode(value)
    case .speechPlayed(let value): fields = try Self.encode(value)
    case .ping, .bye: fields = Data("{}".utf8)
    case .welcome(let value): fields = try Self.encode(value)
    case .workspaces(let value): fields = try Self.encode(value)
    case .state(let value): fields = try Self.encode(value)
    case .reply(let value): fields = try Self.encode(value)
    case .sentence(let value): fields = try Self.encode(value)
    case .speechChunk(let value):
      fields = try Self.encode(ChunkFields(n: value.n, index: value.index))
      body = value.bytes
    case .speechStop(let value): fields = try Self.encode(value)
    case .face(let value): fields = try Self.encode(value)
    case .ack(let value): fields = try Self.encode(value)
    }
    return WatchEnvelope(
      version: version, kind: kind, session: session, sequence: sequence, fields: fields,
      body: body)
  }

  /// The message an envelope holds. A `hello` is read whatever its version (it names the versions
  /// the watch speaks); any other message of a version this side does not speak is
  /// `unsupportedVersion`, and a kind it does not know is `unknownKind`.
  public init(envelope: WatchEnvelope, versions: ClosedRange<Int> = WatchVersion.ours) throws {
    if envelope.kind != "hello", !versions.contains(envelope.version) {
      throw WatchRelayError.unsupportedVersion
    }
    let fields = envelope.fields
    switch envelope.kind {
    case "hello": self = .hello(try Self.decode(fields))
    case "select": self = .select(try Self.decode(fields))
    case "prompt": self = .prompt(try Self.decode(fields))
    case "stop": self = .stop(try Self.decode(fields))
    case "permissionAnswer": self = .permissionAnswer(try Self.decode(fields))
    case "faceRequest": self = .faceRequest(try Self.decode(fields))
    case "speechPlayed": self = .speechPlayed(try Self.decode(fields))
    case "ping": self = .ping
    case "bye": self = .bye
    case "welcome": self = .welcome(try Self.decode(fields))
    case "workspaces": self = .workspaces(try Self.decode(fields))
    case "state": self = .state(try Self.decode(fields))
    case "reply": self = .reply(try Self.decode(fields))
    case "sentence": self = .sentence(try Self.decode(fields))
    case "speechChunk":
      let chunk: ChunkFields = try Self.decode(fields)
      guard let bytes = envelope.body else { throw WatchRelayError.malformed("no body") }
      self = .speechChunk(WatchSpeechChunk(n: chunk.n, index: chunk.index, bytes: bytes))
    case "speechStop": self = .speechStop(try Self.decode(fields))
    case "face": self = .face(try Self.decode(fields))
    case "ack": self = .ack(try Self.decode(fields))
    default: throw WatchRelayError.unknownKind(envelope.kind)
    }
    try validate()
  }

  private struct ChunkFields: Codable {
    var n: Int
    var index: Int
  }

  private static func encode<Value: Encodable>(_ value: Value) throws -> Data {
    let encoder = JSONEncoder()
    encoder.outputFormatting = [.sortedKeys, .withoutEscapingSlashes]
    do { return try encoder.encode(value) } catch {
      throw WatchRelayError.malformed("not encodable")
    }
  }

  private static func decode<Value: Decodable>(_ fields: Data) throws -> Value {
    do { return try JSONDecoder().decode(Value.self, from: fields) } catch {
      throw WatchRelayError.malformed("\(Value.self) does not read")
    }
  }
}
