import CoreGraphics
import SwiftUI

/// What the views that show a stage know of the person's sight of it. A view only reports this;
/// `AvatarPace` says what the stage does with it.
struct AvatarSight: Equatable, Sendable {
  /// Somebody can see the stage.
  var onScreen: Bool
  /// The app that shows it is the one the person works in.
  var appActive: Bool

  /// Whether the scene of a phone or an iPad hides what it holds when it is not the active one.
  /// A Mac's window is seen while another app is in front.
  #if os(iOS)
    static let inactiveSceneHides = true
  #else
    static let inactiveSceneHides = false
  #endif

  /// Whether a stage is on screen: the host says its window and its pane are (`visible`), the
  /// pane gave it some room, and its scene shows it.
  static func onScreen(
    visible: Bool, size: CGSize, scene: ScenePhase, inactiveSceneHides: Bool
  ) -> Bool {
    visible && size.width > 0 && size.height > 0 && scene != .background
      && (scene == .active || !inactiveSceneHides)
  }
}

/// How a stage moves now: the one rule of which states move, how often, and under which sight
/// (docs/avatar-runtime.md, "When a face moves").
enum AvatarPace: Equatable, Sendable {
  /// Nobody sees the stage: no frame and no timer.
  case none
  /// One picture of the state, and then nothing until something changes.
  case still
  /// The slow life of a face that waits.
  case idle
  /// A face that listens or thinks, and one that has just changed state.
  case attentive
  /// The mouth moves.
  case speaking

  /// Pictures a second of a face that waits. Its sway and its breath move a point of the largest
  /// picture a few pixels a second, so at this rate under a pixel between two pictures; it is
  /// between the two rates of drawn animation, 12 ("on twos") and 8 ("on threes").
  static let idlePerSecond = 10.0
  /// For how long after a change of state an idle face still moves as an attentive one, in
  /// seconds: the head goes to its place, and the mouth closes and comes to rest.
  static let settleSeconds = 1.5

  /// `sinceChange` is the seconds of frames since the state last changed where the person saw it.
  static func of(
    state: AvatarState, sight: AvatarSight, reducesMotion: Bool, holdsStill: Bool,
    sinceChange: Double
  ) -> AvatarPace {
    guard sight.onScreen else { return .none }
    if reducesMotion || holdsStill { return .still }
    switch state {
    case .speaking: return .speaking
    case .listening, .thinking: return .attentive
    case .idle:
      if sinceChange < settleSeconds { return .attentive }
      return sight.appActive ? .idle : .still
    }
  }

  /// The time between two steps at this pace, or nil when no next step is due.
  func interval(_ settings: AvatarStageSettings) -> Double? {
    switch self {
    case .none, .still: nil
    case .idle: max(settings.interval, 1 / Self.idlePerSecond)
    case .attentive: settings.interval
    case .speaking: settings.speakingInterval
    }
  }
}
