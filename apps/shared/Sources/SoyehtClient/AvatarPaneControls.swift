import SwiftUI

/// What the line under the avatar's stage says: why the voice is not running, or what the avatar
/// is doing. Nothing while it is idle: the conversation below is the place for words.
public enum AvatarPaneCaption {
  public static func text(state: AvatarState, notice: String?) -> String? {
    if let notice { return notice }
    switch state {
    case .idle: return nil
    case .listening: return "Listening"
    case .thinking: return "Thinking"
    case .speaking: return "Speaking"
    }
  }
}

/// The line under the avatar's stage: what the avatar is doing, and the two buttons of the pane,
/// one for reading the replies aloud and one for talking by voice. The composer below it is the
/// agent's own; the two paths meet in the same conversation.
public struct AvatarPaneControls: View {
  let session: AvatarPaneSession
  let style: AgentConversationStyle

  public init(session: AvatarPaneSession, style: AgentConversationStyle) {
    self.session = session
    self.style = style
  }

  private var inset: CGFloat {
    style.canonicalLayout ? PaneInteriorMetrics.cardPadding : PaneInteriorMetrics.phoneInset
  }

  public var body: some View {
    HStack(spacing: PaneInteriorMetrics.compactSpacing) {
      if let caption = AvatarPaneCaption.text(state: session.state, notice: session.notice) {
        Text(caption)
          .font(style.captionFont)
          .foregroundStyle(session.notice == nil ? style.secondary : style.warning)
          .lineLimit(2)
          .accessibilityIdentifier("avatar-caption")
      }
      Spacer(minLength: 0)
      AgentComposerIconButton(
        systemImage: session.speakReplies ? "speaker.wave.2.fill" : "speaker.slash", style: style,
        active: session.speakReplies
      ) { session.speakReplies.toggle() }
      .accessibilityLabel("Read replies aloud")
      .accessibilityValue(session.speakReplies ? "On" : "Off")
      .accessibilityIdentifier("avatar-speak-replies")
      AgentComposerIconButton(
        systemImage: session.voiceOn ? "mic.fill" : "mic", style: style, active: session.voiceOn
      ) { session.toggleVoice() }
      .accessibilityLabel(session.voiceOn ? "End the voice conversation" : "Talk by voice")
      .accessibilityIdentifier("avatar-voice")
    }
    .padding(.horizontal, inset)
    .padding(.vertical, PaneInteriorMetrics.tightSpacing)
    .background(style.face)
  }
}
