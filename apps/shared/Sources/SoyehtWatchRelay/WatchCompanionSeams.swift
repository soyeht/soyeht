import Foundation
import SoyehtProtocol

/// Why the watch's link to the phone did not carry a message.
public enum WatchLinkError: Error, Sendable {
  case unreachable
  case failed
}

/// The watch's link to the phone: the app implements it over `WCSession`, a test with a fake.
/// Envelopes in, envelopes out; the dictionary is the link's business (contract 21 section 1).
@MainActor public protocol WatchPhoneLink: AnyObject {
  /// Whether the phone's app can be reached now.
  var isReachable: Bool { get }
  /// The latest application context the system holds, which is there before the phone answers.
  var receivedContext: WatchEnvelope? { get }
  /// Sends a message and waits for the phone's answer.
  func send(_ envelope: WatchEnvelope) async throws -> WatchEnvelope?
  /// What the companion does with a message of the phone; its result is the answer.
  var receive: (@MainActor (WatchEnvelope) async -> WatchEnvelope?)? { get set }
  var onContext: (@MainActor (WatchEnvelope) -> Void)? { get set }
  /// A file arrived: its copy is the receiver's to read and remove.
  var onFile: (@MainActor (URL, WatchEnvelope) -> Void)? { get set }
  var onReachabilityChange: (@MainActor () -> Void)? { get set }
}

/// How the play of a sentence's audio ended.
public enum WatchPlayback: Equatable, Sendable {
  /// It played to its end.
  case played
  /// It was stopped (by the person, or by another sentence taking its place): the phone is not
  /// told it was played.
  case stopped
  /// It could not play (the sound did not decode, or the speaker was not there): the phone is
  /// told, as for a sentence that has no sound, so that it goes on.
  case failed
}

/// Plays the audio of a sentence. The app implements it over the audio the watch has.
@MainActor public protocol WatchSpeechPlayer: AnyObject {
  /// Plays a WAV file and returns when it ends, and how.
  func play(_ wav: Data) async -> WatchPlayback
  func stop()
  /// Where the sound that plays is, in seconds, and how loud it is (0 to 1).
  var position: Double { get }
  var level: Float { get }
}

/// What the avatar's face shows (contract 21 section 6). The raw values are the avatar runtime's
/// states, which the app maps one to one.
public enum WatchMood: String, Sendable {
  case idle, listening, thinking, speaking
}

/// Why the face is still and says so.
public enum WatchConnection: Equatable, Sendable {
  case connecting
  case ready
  /// The system says the phone is not reachable (its app is not running, or it is locked or away).
  case phoneUnreachable
  /// The phone's app and the watch's do not speak a version in common; `phoneIsOlder` says which
  /// one needs the update.
  case versionMismatch(phoneIsOlder: Bool)
}

/// The words the watch shows when it cannot do what the person asks (contract 21 sections 11 and
/// 13). They are one place, so a test and a vector pin them.
public enum WatchWording {
  public static let phoneUnreachable = "iPhone not reachable"
  public static let engineOffline = "The computer is not reachable"
  public static let unpaired = "Open Soyeht on the iPhone to pair"
  public static let updatePhone = "Update Soyeht on the iPhone"
  public static let updateWatch = "Update Soyeht on the watch"
  public static let promptTooLong = "Your reply is too long to send."

  /// The line under a still face, or nil when nothing stops the conversation.
  public static func line(connection: WatchConnection, engine: WatchEngineStatus) -> String? {
    switch connection {
    case .phoneUnreachable: return phoneUnreachable
    case .versionMismatch(let phoneIsOlder): return phoneIsOlder ? updatePhone : updateWatch
    case .connecting, .ready:
      switch engine {
      case .online: return nil
      case .unpaired: return unpaired
      // A status a later phone sends is a computer that cannot be reached, as far as this watch
      // can tell.
      case .offline, .other: return engineOffline
      }
    }
  }

  /// What the avatar's face shows: a state of the conversation, in the order of the contract's
  /// table.
  public static func mood(
    inputOpen: Bool, speaking: Bool, working: Bool
  ) -> WatchMood {
    if inputOpen { return .listening }
    if speaking { return .speaking }
    return working ? .thinking : .idle
  }
}

/// What the watch keeps between runs: the workspace the person showed last, so that a wrist raise
/// with the phone out of reach starts there. The app implements it over its own defaults.
@MainActor public protocol WatchSelectionMemory: AnyObject {
  var workspaceId: String? { get set }
}

/// A memory that lasts as long as the companion does.
@MainActor public final class WatchTransientSelection: WatchSelectionMemory {
  public var workspaceId: String?
  public init(workspaceId: String? = nil) { self.workspaceId = workspaceId }
}
