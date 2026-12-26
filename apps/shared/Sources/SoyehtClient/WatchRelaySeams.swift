import Foundation
import SoyehtProtocol
import SoyehtVoice
import SoyehtWatchRelay

/// The phone's link to the watch: the app implements it over `WCSession` (the one file of the
/// iPhone app that imports WatchConnectivity), and a test implements it with a fake. Every message
/// is an envelope; turning it into the system's dictionary is the link's part (contract 21
/// section 1).
@MainActor public protocol WatchTransport: AnyObject {
  /// Whether the watch's app can be reached now.
  var isReachable: Bool { get }
  /// Whether a watch is paired with this phone and has the watch app installed. Nothing is made
  /// for a watch that is not there.
  var hasWatchApp: Bool { get }
  /// The system says the watch's app became reachable or stopped being so.
  var onReachabilityChange: (@MainActor () -> Void)? { get set }
  /// The system's session was activated: what it holds from earlier runs (`outstandingFaceIds`)
  /// can be read from now on.
  var onActivate: (@MainActor () -> Void)? { get set }
  /// The system's session ended, because another watch became the active one: what was queued is
  /// gone.
  var onDeactivate: (@MainActor () -> Void)? { get set }
  /// A watch was paired or unpaired, or its app installed or removed.
  var onWatchStateChange: (@MainActor () -> Void)? { get set }
  /// A file transfer ended, whether it arrived or not.
  var onTransferFinished: (@MainActor (URL) -> Void)? { get set }
  /// What the relay does with a message of the watch; its result is the reply the watch waits for.
  var receive: (@MainActor (WatchEnvelope) async -> WatchEnvelope?)? { get set }
  /// Sends a message and waits for the watch's answer to it.
  func send(_ envelope: WatchEnvelope) async throws -> WatchEnvelope?
  /// Makes `envelope` the application context: the latest one is what a watch finds when it starts.
  func publish(_ envelope: WatchEnvelope)
  /// Queues a file for the watch, with `envelope` as its metadata.
  func transfer(file: URL, _ envelope: WatchEnvelope)
  /// The face ids of the transfers the system still holds. They outlive the app that queued them,
  /// so a phone that starts again finds the ones of its last run.
  var outstandingFaceIds: Set<String> { get }
  /// Asks the system to keep the phone's app running while a watch is being served, or no longer.
  func keepAwake(_ on: Bool)
}

/// Where the phone's package of an avatar is: the seam the avatar library (ADR 0166 slice 12)
/// implements. `AvatarFaces`, which the phone draws from today, does.
public protocol WatchFaceSource: Sendable {
  /// The folder of the package to send for `avatarId`, or nil when this phone has none.
  func faceFolder(for avatarId: String) -> URL?
}

/// Renders a sentence in the voice of a workspace's avatar, for the watch to play.
@MainActor public protocol WatchSpeechSource: AnyObject {
  func speak(_ sentence: String, workspaceId: String) async throws -> SynthesizedSpeech
}

/// A workspace that has an avatar, as the relay lists it.
struct WatchRelayWorkspace: Equatable {
  let workspaceId: String
  let name: String
  let avatarId: String
  var faceVersion: UInt64 = 0
}

/// What the relay needs of the client it serves: the avatar panes' conversation (the same seam an
/// avatar pane has) and what only the relay asks.
@MainActor protocol WatchRelayHost: AvatarPaneHost {
  var engine: WatchEngineStatus { get }
  /// The open workspaces that have an avatar, in the phone's order.
  func avatarWorkspaces() -> [WatchRelayWorkspace]
  /// The conversation with the avatar of a workspace, which the phone's own pane shares.
  func session(forWorkspace workspaceId: String) -> AvatarPaneSession?
  /// The question the agent of `paneId` waits on, if any.
  func permission(of paneId: String) -> PermissionRequest?
  func answerPermission(paneId: String, requestId: String, optionId: String) async throws
}
