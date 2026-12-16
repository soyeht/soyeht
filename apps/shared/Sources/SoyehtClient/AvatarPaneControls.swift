import SwiftUI

/// What the line under the avatar's stage says: why the voice is not running, or what the avatar
/// is doing. Nothing while it is idle: the conversation below is the place for words.
public enum AvatarPaneCaption {
  /// The line and whether it is a notice (a failure) rather than the avatar's state.
  public static func line(state: AvatarState, notice: String?) -> (text: String, isNotice: Bool)? {
    if let notice { return (notice, true) }
    switch state {
    case .idle: return nil
    case .listening: return ("Listening", false)
    case .thinking: return ("Thinking", false)
    case .speaking: return ("Speaking", false)
    }
  }
}

/// The line under the avatar's stage: what the avatar is doing, and the two buttons of the pane,
/// one for reading the replies aloud and one for talking by voice, and the one that opens the
/// avatar's settings. The composer below it is the agent's own; the two paths meet in the same
/// conversation.
public struct AvatarPaneControls: View {
  let session: AvatarPaneSession
  let style: AgentConversationStyle
  let openSettings: () -> Void

  public init(
    session: AvatarPaneSession, style: AgentConversationStyle,
    openSettings: @escaping () -> Void
  ) {
    self.session = session
    self.style = style
    self.openSettings = openSettings
  }

  private var inset: CGFloat {
    style.canonicalLayout ? PaneInteriorMetrics.cardPadding : PaneInteriorMetrics.phoneInset
  }

  public var body: some View {
    HStack(spacing: PaneInteriorMetrics.compactSpacing) {
      if let line = AvatarPaneCaption.line(state: session.state, notice: session.notice) {
        Text(line.text)
          .font(style.captionFont)
          .foregroundStyle(line.isNotice ? style.warning : style.secondary)
          .lineLimit(2)
          .accessibilityIdentifier("avatar-caption")
      }
      Spacer(minLength: 0)
      AgentComposerIconButton(systemImage: "slider.horizontal.3", style: style) { openSettings() }
        .accessibilityLabel("Avatar settings")
        .accessibilityIdentifier("avatar-settings-open")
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

/// The avatar's stage in a pane: its face on a flat surface of the palette, or a line saying that
/// this device has no picture for the avatar. A package that did not load says so by its kind. A
/// click or a tap on it stops the avatar speaking. The host adds what is its own: the Mac stops
/// the face while its window is covered, and each host says when the stage is shown.
public struct AvatarPaneStage: View {
  let session: AvatarPaneSession
  let style: AgentConversationStyle
  let background: Color
  let visible: Bool
  let shrinks: Bool

  /// `shrinks` lets the host's column give the stage less than its full height, down to the
  /// collapsed one, when the pane is short (`AgentPaneFit`); otherwise the stage is always full.
  public init(
    session: AvatarPaneSession, style: AgentConversationStyle, background: Color,
    visible: Bool = true, shrinks: Bool = false
  ) {
    self.session = session
    self.style = style
    self.background = background
    self.visible = visible
    self.shrinks = shrinks
  }

  public var body: some View {
    ZStack {
      if let model = session.stage {
        AvatarStageView(model: model, visible: visible)
        if let text = model.failureText { caption(text) }
      } else {
        caption(session.faceCaption)
      }
    }
    .frame(maxWidth: .infinity)
    .modifier(AvatarStageHeight(shrinks: shrinks))
    .background(background)
    .contentShape(Rectangle())
    .onTapGesture { session.interrupt() }
    .accessibilityIdentifier("avatar-stage")
  }

  private func caption(_ text: String) -> some View {
    Text(verbatim: text)
      .font(style.controlFont)
      .foregroundStyle(style.secondary)
      .multilineTextAlignment(.center)
      .padding(PaneInteriorMetrics.cardPadding)
  }
}

/// The height of the avatar's stage: the full one, or any between the collapsed one and the full
/// one when the pane's column may shrink it, which asks for the full one first.
private struct AvatarStageHeight: ViewModifier {
  let shrinks: Bool

  func body(content: Content) -> some View {
    if shrinks {
      content.frame(
        minHeight: DesignTokens.Layout.avatarStageCollapsedHeight,
        idealHeight: DesignTokens.Layout.avatarStageHeight,
        maxHeight: DesignTokens.Layout.avatarStageHeight)
    } else {
      content.frame(height: DesignTokens.Layout.avatarStageHeight)
    }
  }
}
