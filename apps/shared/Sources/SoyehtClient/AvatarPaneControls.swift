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
        AvatarCaptionText(line: line, style: style, dismiss: session.dismissNotice)
      }
      Spacer(minLength: 0)
      AvatarVoiceButtons(session: session, style: style, openSettings: openSettings)
    }
    .padding(.horizontal, inset)
    .padding(.vertical, PaneInteriorMetrics.tightSpacing)
    .background(style.face)
  }
}

/// What the avatar is doing, in one line, or why its voice is not running: a sentence the person
/// has to read whole, so it takes the lines it needs, and has a button that closes it.
struct AvatarCaptionText: View {
  let line: (text: String, isNotice: Bool)
  let style: AgentConversationStyle
  let dismiss: () -> Void

  var body: some View {
    HStack(alignment: .firstTextBaseline, spacing: PaneInteriorMetrics.tightSpacing) {
      Text(line.text)
        .foregroundStyle(line.isNotice ? style.warning : style.secondary)
        .lineLimit(line.isNotice ? nil : 1)
        .fixedSize(horizontal: false, vertical: true)
        .accessibilityIdentifier("avatar-caption")
      if line.isNotice {
        Button(action: dismiss) {
          Image(systemName: "xmark").foregroundStyle(style.secondary)
            #if os(iOS)
              .frame(
                width: PaneInteriorMetrics.touchTarget, height: PaneInteriorMetrics.touchTarget)
            #endif
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel("Close the notice")
        .accessibilityIdentifier("avatar-notice-close")
      }
    }
    .font(style.captionFont)
  }
}

/// The three buttons of an avatar pane: its settings, reading the replies aloud, and talking.
struct AvatarVoiceButtons: View {
  let session: AvatarPaneSession
  let style: AgentConversationStyle
  let openSettings: () -> Void

  var body: some View {
    HStack(spacing: PaneInteriorMetrics.compactSpacing) {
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
  }
}

/// The line and the buttons of an avatar that is docked in a pane: under its square, or beside it
/// when the pane has no room under it. What the avatar is doing is one line, which keeps its height
/// when it has nothing to say, so that the conversation does not move when the avatar starts to
/// listen. A notice takes the lines it needs, and the layout gives them to it (`AgentPaneLayout`).
struct AvatarDockControls: View {
  let session: AvatarPaneSession
  let style: AgentConversationStyle
  let openSettings: () -> Void

  var body: some View {
    VStack(spacing: PaneInteriorMetrics.compactSpacing) {
      if let line = AvatarPaneCaption.line(state: session.state, notice: session.notice) {
        AvatarCaptionText(line: line, style: style, dismiss: session.dismissNotice)
          .multilineTextAlignment(.center)
      } else {
        Text(verbatim: " ").font(style.captionFont).hidden().accessibilityHidden(true)
      }
      AvatarVoiceButtons(session: session, style: style, openSettings: openSettings)
    }
    .frame(maxWidth: .infinity)
  }
}

/// The avatar's stage in a pane: its face on a flat surface of the palette, or a line saying that
/// this device has no picture for the avatar. A package that did not load says so by its kind. A
/// click or a tap on it stops the avatar speaking. The host adds what is its own: the Mac says
/// when its window is covered and when the app is not the active one, and each host says when the
/// stage is shown.
public struct AvatarPaneStage: View {
  let session: AvatarPaneSession
  let style: AgentConversationStyle
  let background: Color
  let visible: Bool
  let appActive: Bool
  let docked: Bool

  /// `docked` is a stage that fills the square its pane's column gives it, with the rounded
  /// corners of a card (`AgentPaneColumn`); otherwise it is a band of the stage's own height.
  public init(
    session: AvatarPaneSession, style: AgentConversationStyle, background: Color,
    visible: Bool = true, appActive: Bool = true, docked: Bool = false
  ) {
    self.session = session
    self.style = style
    self.background = background
    self.visible = visible
    self.appActive = appActive
    self.docked = docked
  }

  public var body: some View {
    ZStack {
      if let model = session.stage {
        // A face package that changed is another model: its own view, so that the old model
        // loses its viewer and stops, and the new one gets one.
        AvatarStageView(model: model, visible: visible, appActive: appActive)
          .id(ObjectIdentifier(model))
        if let text = model.failureText { caption(text) }
      } else {
        VStack(spacing: PaneInteriorMetrics.compactSpacing) {
          caption(session.faceCaption)
          if session.canRetryFace {
            Button(AvatarFaceState.tryAgainButton, action: session.retryFace)
              .font(style.controlFont)
              .foregroundStyle(.tint)
              .buttonStyle(.plain)
              .accessibilityIdentifier("avatar-face-retry")
          }
        }
      }
    }
    .modifier(AvatarStageFrame(docked: docked, background: background))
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

/// The frame of the avatar's stage: the full height of a band across the pane, or the whole of
/// the square the pane's column gives it. The square's background is drawn before the corners are
/// cut, so that it is rounded too.
private struct AvatarStageFrame: ViewModifier {
  let docked: Bool
  let background: Color

  func body(content: Content) -> some View {
    if docked {
      content
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(background)
        .clipShape(RoundedRectangle(cornerRadius: DesignTokens.Radius.card))
    } else {
      content.frame(maxWidth: .infinity).frame(height: DesignTokens.Layout.avatarStageHeight)
        .background(background)
    }
  }
}
