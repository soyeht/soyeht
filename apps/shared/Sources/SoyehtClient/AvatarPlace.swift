import Foundation

/// Which side of an avatar pane the avatar is on.
public enum AvatarDock: Equatable, Sendable {
  /// Beside the conversation, which has the room that is left.
  case left
  /// Above the conversation.
  case top
}

/// What the avatar's pane must keep for the conversation, and what the avatar takes: the numbers
/// of the client that draws it, so the rule is the same on every client.
public struct AvatarPlaceNeeds: Equatable, Sendable {
  /// The width the conversation needs to show its composer with the send button.
  public var conversationWidth: Double
  /// The height the conversation needs to show its transcript and its composer.
  public var conversationHeight: Double
  /// The height of what stands under the avatar's square: its line and its buttons.
  public var under: Double
  /// The room left at each side of the avatar, and above it.
  public var insetX: Double
  public var insetY: Double
  /// The side of the avatar at most, and at least.
  public var largest: Double
  public var smallest: Double

  public init(
    conversationWidth: Double, conversationHeight: Double, under: Double, insetX: Double,
    insetY: Double, largest: Double, smallest: Double
  ) {
    self.conversationWidth = conversationWidth
    self.conversationHeight = conversationHeight
    self.under = under
    self.insetX = insetX
    self.insetY = insetY
    self.largest = largest
    self.smallest = smallest
  }
}

/// Where the avatar is and how big.
public struct AvatarPlace: Equatable, Sendable {
  public var dock: AvatarDock
  public var side: Double
  /// The pane has no room for the avatar's line and buttons under it: they stand beside it, and
  /// the avatar is the smallest it gets.
  public var compact: Bool

  /// Where a pane body of `width` by `height` points puts the avatar (`avatarPlace` of
  /// `contracts/vectors/pane-header.json`). In a body wider than tall the avatar is left of the
  /// conversation, as big as the room beside it allows once the conversation has its width; if
  /// even the smallest does not fit there, or the body is as tall as it is wide or taller, it is
  /// above the conversation, as big as the height allows once the conversation has its height;
  /// and when it does not fit there either it is the smallest, with its buttons beside it.
  public static func place(width: Double, height: Double, needs: AvatarPlaceNeeds) -> AvatarPlace {
    if width > height {
      let side = min(
        needs.largest, width - needs.conversationWidth - needs.insetX,
        height - 2 * needs.insetY - needs.under)
      if side >= needs.smallest { return AvatarPlace(dock: .left, side: side, compact: false) }
    }
    let side = min(
      needs.largest, width - 2 * needs.insetX,
      height - needs.conversationHeight - needs.insetY - needs.under)
    if side >= needs.smallest { return AvatarPlace(dock: .top, side: side, compact: false) }
    return AvatarPlace(dock: .top, side: needs.smallest, compact: true)
  }
}
