import CoreGraphics
import SoyehtProtocol
import SwiftUI

/// What the views that show a stage know of the person's sight of it. A view only reports this;
/// `AvatarPace` says what the stage does with it.
struct AvatarSight: Equatable, Sendable {
  /// Somebody can see the stage.
  var onScreen: Bool
  /// The app that shows it is the one the person works in.
  var appActive: Bool

  /// Whether a phone or an iPad whose scene is not the active one has something else in front of
  /// it: an alert, Control Center, the app switcher. The stage is still seen there. A Mac says
  /// whether its app is active by other means.
  #if os(iOS)
    static let inactiveSceneIsBehind = true
  #else
    static let inactiveSceneIsBehind = false
  #endif

  /// What a view knows, as the rule's two inputs. A stage is on screen when the host says its
  /// window and its pane are (`visible`), the pane gave it some room and its scene is not in the
  /// background.
  static func of(
    visible: Bool, size: CGSize, scene: ScenePhase, appActive: Bool, inactiveSceneIsBehind: Bool
  ) -> AvatarSight {
    AvatarSight(
      onScreen: visible && size.width > 0 && size.height > 0 && scene != .background,
      appActive: appActive && (scene == .active || !inactiveSceneIsBehind))
  }
}

/// How a stage moves now: the one rule of which states move, how often, and under which sight
/// (docs/avatar-runtime.md, "When a face moves").
enum AvatarPace: Equatable, Sendable {
  /// Nobody sees the stage: no frame and no timer.
  case none
  /// One picture of the state, and then nothing until something changes.
  case still
  /// The slow life of a face that waits, and of one that thinks behind another app.
  case idle
  /// A face that listens or thinks, and one that has just begun to wait.
  case attentive
  /// The mouth moves.
  case speaking

  /// The rule, whose cases are `contracts/vectors/avatar-pace.json`. `sinceChange` is the seconds
  /// of steps since the state last changed where the person saw it.
  static func of(
    state: AvatarState, sight: AvatarSight, reducesMotion: Bool, holdsStill: Bool,
    sinceChange: Double
  ) -> AvatarPace {
    guard sight.onScreen else { return .none }
    if reducesMotion || holdsStill { return .still }
    switch state {
    case .speaking: return .speaking
    case .listening: return .attentive
    case .thinking: return sight.appActive ? .attentive : .idle
    case .idle:
      // The head goes to its place and the mouth closes and comes to rest before it slows.
      if sinceChange < ClientPolicy.avatarSettleSeconds { return .attentive }
      return sight.appActive ? .idle : .still
    }
  }

  /// The time between two steps at this pace, or nil when no next step is due.
  func interval(_ settings: AvatarStageSettings) -> Double? {
    switch self {
    case .none, .still: nil
    // Its sway and breath move a point of the largest picture under a pixel between two of these.
    case .idle: max(settings.interval, 1 / Double(ClientPolicy.avatarIdleStepsPerSecond))
    case .attentive: settings.interval
    case .speaking: settings.speakingInterval
    }
  }
}
