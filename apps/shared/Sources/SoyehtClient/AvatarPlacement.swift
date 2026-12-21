import CoreGraphics

/// What an avatar pane keeps for its conversation and what the avatar takes: the numbers of the
/// client that draws it, so that the rule is the same on every client
/// (`contracts/vectors/pane-header.json`, `avatarPlace`).
struct AvatarPlaceNeeds: Equatable {
  /// The width the conversation needs to show its composer with the send button.
  var conversationWidth: CGFloat
  /// The height the conversation needs to show its transcript and its composer.
  var conversationHeight: CGFloat
  /// The height of what stands under the avatar's square: its line and its buttons.
  var under: CGFloat
  /// The width of the buttons in a row: the avatar is never narrower, or they would be squeezed.
  var underWidth: CGFloat
  /// The room left at each side of the avatar, and above it.
  var insetX: CGFloat
  var insetY: CGFloat
  /// The side of the avatar at most, and at least.
  var largest: CGFloat
  var smallest: CGFloat
}

/// Which side of an avatar pane the avatar is on.
enum AvatarDock: Equatable {
  /// Beside the conversation, which has the room that is left.
  case left
  /// Above the conversation.
  case top
}

/// Where the avatar is and how big.
struct AvatarPlace: Equatable {
  let dock: AvatarDock
  let side: CGFloat
  /// The pane has no room for the avatar's line and buttons under it: they stand beside it, and
  /// the avatar is the smallest it gets.
  let compact: Bool
}

enum AvatarPlacement {
  /// The width of the avatar's three buttons in a row (`AvatarVoiceButtons`): the avatar above
  /// them is never narrower, or the buttons would be squeezed.
  static let voiceButtonsWidth =
    3 * AgentComposerMetrics.controlHeight + 2 * PaneInteriorMetrics.compactSpacing

  /// Where a pane body of `width` by `height` points puts the avatar. Beside the conversation
  /// wins whenever the pane can give the conversation the width its composer needs: the avatar is
  /// left of it, as big as the room beside it allows. Only when even the smallest avatar does not
  /// fit there is it above the conversation, as big as the height allows once the conversation
  /// has its height; and when it does not fit there either it is the smallest, with its buttons
  /// beside it. The smallest is the larger of `smallest` and `underWidth`.
  static func place(width: CGFloat, height: CGFloat, needs: AvatarPlaceNeeds) -> AvatarPlace {
    let smallest = max(needs.smallest, needs.underWidth)
    let beside = min(
      needs.largest, width - needs.conversationWidth - needs.insetX,
      height - 2 * needs.insetY - needs.under)
    if beside >= smallest { return AvatarPlace(dock: .left, side: beside, compact: false) }
    let above = min(
      needs.largest, width - 2 * needs.insetX,
      height - needs.conversationHeight - needs.insetY - needs.under)
    if above >= smallest { return AvatarPlace(dock: .top, side: above, compact: false) }
    return AvatarPlace(dock: .top, side: needs.smallest, compact: true)
  }
}
