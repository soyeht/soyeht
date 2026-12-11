import Foundation
import SoyehtProtocol

/// What the avatar of a workspace is doing, for the face on the wrist: the phone says whether the
/// agent works; the watch itself knows when it listens (its input is open) and when it speaks.
public enum WatchEngineStatus: Codable, Equatable, Sendable {
  case online, offline, unpaired
  /// A status a later phone sends: the watch shows it as the computer not being reachable, and a
  /// message that carries it is not refused (an addition needs no version).
  case other(String)

  public init(from decoder: any Decoder) throws {
    switch try decoder.singleValueContainer().decode(String.self) {
    case "online": self = .online
    case "offline": self = .offline
    case "unpaired": self = .unpaired
    case let value: self = .other(value)
    }
  }

  public func encode(to encoder: any Encoder) throws {
    var container = encoder.singleValueContainer()
    switch self {
    case .online: try container.encode("online")
    case .offline: try container.encode("offline")
    case .unpaired: try container.encode("unpaired")
    case .other(let value): try container.encode(value)
    }
  }
}

public struct WatchWorkspace: Codable, Equatable, Sendable {
  public var workspaceId: String
  public var name: String
  public var avatarId: String
  /// The id of the face package the phone holds for the avatar (the hash of its bundle), when it
  /// holds one.
  public var faceId: String?
  public var faceBytes: Int?

  public init(
    workspaceId: String, name: String, avatarId: String, faceId: String? = nil,
    faceBytes: Int? = nil
  ) {
    self.workspaceId = workspaceId
    self.name = name
    self.avatarId = avatarId
    self.faceId = faceId
    self.faceBytes = faceBytes
  }
}

public struct WatchPermissionOption: Codable, Equatable, Sendable {
  public var optionId: String
  /// The engine's kind of the option (`allow_once`, `reject_once`, ...), for the button's weight.
  public var kind: String
  public var name: String

  public init(optionId: String, kind: String, name: String) {
    self.optionId = optionId
    self.kind = kind
    self.name = name
  }
}

/// A question of the agent that waits for the person: what it asks and the answers it takes.
public struct WatchPermissionAsk: Codable, Equatable, Sendable {
  public var requestId: String
  public var title: String
  public var detail: String
  public var options: [WatchPermissionOption]

  public init(
    requestId: String, title: String, detail: String, options: [WatchPermissionOption]
  ) {
    self.requestId = requestId
    self.title = title
    self.detail = detail
    self.options = options
  }
}

public struct WatchHello: Codable, Equatable, Sendable {
  /// The watch's own id, which it keeps: a person with two watches has two.
  public var watchId: String
  public var version: Int
  public var minVersion: Int
  /// The audio codecs the watch plays, in the order it prefers. `wav` is always among them.
  public var codecs: [String]

  public init(watchId: String, version: Int, minVersion: Int, codecs: [String]) {
    self.watchId = watchId
    self.version = version
    self.minVersion = minVersion
    self.codecs = codecs
  }
}

/// The phone's answer to `hello`: what the watch needs to draw its first screen.
public struct WatchWelcome: Codable, Equatable, Sendable {
  public var version: Int
  public var codec: String
  public var engine: WatchEngineStatus
  public var workspaces: [WatchWorkspace]
  public var selected: String?
  public var state: WatchState?
  /// The latest text of the selected workspace's avatar, so the first screen has it.
  public var reply: WatchReply?
  /// The phone has more workspaces with an avatar than `watchWorkspacesMax`.
  public var more: Bool?

  public init(
    version: Int, codec: String, engine: WatchEngineStatus, workspaces: [WatchWorkspace],
    selected: String?, state: WatchState?, reply: WatchReply? = nil, more: Bool? = nil
  ) {
    self.reply = reply
    self.more = more
    self.version = version
    self.codec = codec
    self.engine = engine
    self.workspaces = workspaces
    self.selected = selected
    self.state = state
  }
}

/// The workspaces that have an avatar, and whether the phone reaches the engine. Also what the
/// application context carries, so the watch has it before it reaches the phone.
public struct WatchWorkspaceList: Codable, Equatable, Sendable {
  public var engine: WatchEngineStatus
  public var workspaces: [WatchWorkspace]
  /// The phone has more workspaces with an avatar than `watchWorkspacesMax`.
  public var more: Bool?

  public init(engine: WatchEngineStatus, workspaces: [WatchWorkspace], more: Bool? = nil) {
    self.more = more
    self.engine = engine
    self.workspaces = workspaces
  }
}

/// What a workspace's agent is doing, and the question it waits on.
public struct WatchState: Codable, Equatable, Sendable {
  public var workspaceId: String
  public var working: Bool
  /// Why the phone cannot do what the person asked, in words for the person.
  public var notice: String?
  public var ask: WatchPermissionAsk?

  public init(
    workspaceId: String, working: Bool, notice: String? = nil, ask: WatchPermissionAsk? = nil
  ) {
    self.workspaceId = workspaceId
    self.working = working
    self.notice = notice
    self.ask = ask
  }
}

/// The text of the avatar's latest reply as it grows: the whole of it so far (its end, when it is
/// past `watchReplyChars`), not what is new.
public struct WatchReply: Codable, Equatable, Sendable {
  public var workspaceId: String
  public var replyId: String
  public var text: String
  public var clipped: Bool
  public var final: Bool

  public init(
    workspaceId: String, replyId: String, text: String, clipped: Bool, final: Bool
  ) {
    self.workspaceId = workspaceId
    self.replyId = replyId
    self.text = text
    self.clipped = clipped
    self.final = final
  }
}

public struct WatchTiming: Codable, Equatable, Sendable {
  public static let word = "word"
  public static let phoneme = "phoneme"

  /// `word` or `phoneme`; a timing of another kind (a later version's) is ignored.
  public var kind: String
  public var text: String
  public var ms: Int

  /// The timings of a kind this version knows; one of a later version's is left out.
  public static func known(_ timings: [WatchTiming]?) -> [WatchTiming] {
    (timings ?? []).filter { $0.kind == word || $0.kind == phoneme }
  }

  public init(kind: String, text: String, ms: Int) {
    self.kind = kind
    self.text = text
    self.ms = ms
  }
}

/// The audio of a sentence that follows in `speechChunk` messages.
public struct WatchSpeech: Codable, Equatable, Sendable {
  public var codec: String
  public var sampleRate: Int
  public var bytes: Int
  public var chunks: Int
  public var timings: [WatchTiming]?

  public init(
    codec: String, sampleRate: Int, bytes: Int, chunks: Int, timings: [WatchTiming]? = nil
  ) {
    self.codec = codec
    self.sampleRate = sampleRate
    self.bytes = bytes
    self.chunks = chunks
    self.timings = timings
  }
}

/// One sentence to say. `n` numbers the sentences of a session from 1, in the order to play them.
public struct WatchSentence: Codable, Equatable, Sendable {
  public var workspaceId: String
  public var replyId: String
  public var n: Int
  public var text: String
  /// Nil when the phone could not render the sentence: the watch shows it and says nothing.
  public var speech: WatchSpeech?

  public init(
    workspaceId: String, replyId: String, n: Int, text: String, speech: WatchSpeech?
  ) {
    self.workspaceId = workspaceId
    self.replyId = replyId
    self.n = n
    self.text = text
    self.speech = speech
  }
}

/// A part of the audio of sentence `n`; the bytes are the envelope's body.
public struct WatchSpeechChunk: Equatable, Sendable {
  public var n: Int
  public var index: Int
  public var bytes: Data

  public init(n: Int, index: Int, bytes: Data) {
    self.n = n
    self.index = index
    self.bytes = bytes
  }
}

/// The audio of sentences `n` up to `upTo` that has not been played is not to be (the person
/// stopped the avatar).
public struct WatchSpeechStop: Codable, Equatable, Sendable {
  public var upTo: Int

  public init(upTo: Int) { self.upTo = upTo }
}

public struct WatchSelect: Codable, Equatable, Sendable {
  public var workspaceId: String

  public init(workspaceId: String) { self.workspaceId = workspaceId }
}

public struct WatchPrompt: Codable, Equatable, Sendable {
  public var workspaceId: String
  /// Names the prompt: one the phone has taken is not sent again when the watch repeats it
  /// because it did not hear the answer.
  public var key: String
  public var text: String

  public init(workspaceId: String, key: String, text: String) {
    self.workspaceId = workspaceId
    self.key = key
    self.text = text
  }
}

public struct WatchPermissionAnswer: Codable, Equatable, Sendable {
  public var workspaceId: String
  public var requestId: String
  public var optionId: String

  public init(workspaceId: String, requestId: String, optionId: String) {
    self.workspaceId = workspaceId
    self.requestId = requestId
    self.optionId = optionId
  }
}

/// The sentence `n` was played to its end, or dropped: the phone may send one more.
public struct WatchSpeechPlayed: Codable, Equatable, Sendable {
  public var n: Int

  public init(n: Int) { self.n = n }
}

/// The face package the phone sends as a file; this is the file's metadata.
public struct WatchFace: Codable, Equatable, Sendable {
  public var faceId: String
  public var avatarId: String
  public var bytes: Int

  public init(faceId: String, avatarId: String, bytes: Int) {
    self.faceId = faceId
    self.avatarId = avatarId
    self.bytes = bytes
  }
}

public struct WatchFaceRequest: Codable, Equatable, Sendable {
  public var faceId: String

  public init(faceId: String) { self.faceId = faceId }
}

/// The answer to a message that has one. `code` says why `ok` is false (contract 21 section 6).
public struct WatchAck: Codable, Equatable, Sendable {
  public var ok: Bool
  public var code: String?
  /// With `unsupported_version`: the versions the sender of the answer speaks.
  public var versions: [Int]?

  public init(ok: Bool, code: String? = nil, versions: [Int]? = nil) {
    self.ok = ok
    self.code = code
    self.versions = versions
  }

  public static let accepted = WatchAck(ok: true)

  public static func refused(_ code: String) -> WatchAck { WatchAck(ok: false, code: code) }

  /// The codes of contract 21 section 5.
  public enum Code {
    public static let helloNeeded = "hello_needed"
    public static let unsupportedVersion = "unsupported_version"
    public static let unknownKind = "unknown_kind"
    public static let malformed = "malformed"
    public static let unknownWorkspace = "unknown_workspace"
    public static let unknownRequest = "unknown_request"
    public static let engineOffline = "engine_offline"
    public static let noFace = "no_face"
    public static let refused = "refused"
  }
}

/// Every message of the relay. The kinds the watch sends come first, then the phone's.
public enum WatchMessage: Equatable, Sendable {
  case hello(WatchHello)
  case select(WatchSelect)
  case prompt(WatchPrompt)
  case stop(WatchSelect)
  case permissionAnswer(WatchPermissionAnswer)
  case faceRequest(WatchFaceRequest)
  case speechPlayed(WatchSpeechPlayed)
  case ping
  case bye

  case welcome(WatchWelcome)
  case workspaces(WatchWorkspaceList)
  case state(WatchState)
  case reply(WatchReply)
  case sentence(WatchSentence)
  case speechChunk(WatchSpeechChunk)
  case speechStop(WatchSpeechStop)
  case face(WatchFace)
  case ack(WatchAck)
}
