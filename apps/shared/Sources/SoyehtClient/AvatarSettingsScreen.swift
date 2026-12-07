import SwiftUI

/// The avatar screen of one workspace, the same on the Mac sheet and the phone (ADR 0166 section
/// 3): title, the sections in the order of the design (picture, name, agent, hearing, voice,
/// persona), and the bar with Cancel and Save. A host presents it and dismisses it from the two
/// closures; it adds nothing of its own. Flat, and only palette roles.
public struct AvatarSettingsScreen: View {
  let model: AvatarSettingsModel
  let style: AgentConversationStyle
  let close: () -> Void

  public init(
    model: AvatarSettingsModel, style: AgentConversationStyle, close: @escaping () -> Void
  ) {
    self.model = model
    self.style = style
    self.close = close
  }

  private var inset: CGFloat {
    style.canonicalLayout ? PaneInteriorMetrics.cardPadding : PaneInteriorMetrics.phoneInset
  }

  public var body: some View {
    VStack(spacing: 0) {
      Text("Avatar")
        .font(style.headingFont).foregroundStyle(style.ink)
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(inset)
        .accessibilityAddTraits(.isHeader)
      ScrollView {
        VStack(alignment: .leading, spacing: PaneInteriorMetrics.stackSpacing) {
          AvatarPictureSection(model: model, style: style)
          AvatarAgentSection(model: model, style: style)
          AvatarHearingSection(model: model, style: style)
          AvatarVoiceSection(model: model, style: style)
          AvatarPersonaSection(model: model, style: style)
        }
        .padding(.horizontal, inset)
        .padding(.bottom, inset)
      }
      AvatarSettingsBar(model: model, style: style, close: close)
    }
    .background(style.face)
    .task { model.refresh() }
    .onDisappear { model.voiceTest.stop() }
    .accessibilityElement(children: .contain)
    .accessibilityIdentifier("avatar-settings")
  }
}

/// The line that says what stops Save or what failed, with Cancel and Save.
struct AvatarSettingsBar: View {
  let model: AvatarSettingsModel
  let style: AgentConversationStyle
  let close: () -> Void

  var body: some View {
    HStack(spacing: PaneInteriorMetrics.rowSpacing) {
      if let text = model.statusText {
        Text(text)
          .font(style.captionFont)
          .foregroundStyle(model.failure == nil ? style.secondary : style.danger)
          .lineLimit(3)
          .accessibilityIdentifier("avatar-settings-status")
      }
      Spacer(minLength: 0)
      Button("Cancel", action: close)
        .buttonStyle(PanePillButtonStyle(.secondary, style: style))
        .accessibilityIdentifier("avatar-settings-cancel")
      Button("Save") {
        Task { if await model.save() { close() } }
      }
      .buttonStyle(PanePillButtonStyle(.primary, style: style))
      .disabled(!model.canSave)
      .accessibilityIdentifier("avatar-settings-save")
    }
    .padding(PaneInteriorMetrics.cardPadding)
    .background(style.canvas)
  }
}

/// A heading and what goes under it, the rhythm of every section of the screen.
struct AvatarSettingsGroup<Content: View>: View {
  let title: String
  let style: AgentConversationStyle
  @ViewBuilder let content: Content

  var body: some View {
    VStack(alignment: .leading, spacing: PaneInteriorMetrics.compactSpacing) {
      Text(title)
        .font(style.controlFont.weight(.bold)).foregroundStyle(style.secondary)
        .accessibilityAddTraits(.isHeader)
      content
    }
    .frame(maxWidth: .infinity, alignment: .leading)
  }
}

/// A label on the left and a menu on the right: the line of the dictation screen's language.
struct AvatarMenuRow<Items: View>: View {
  let title: String
  let value: String
  let style: AgentConversationStyle
  let identifier: String
  @ViewBuilder let items: Items

  var body: some View {
    ViewThatFits(in: .horizontal) {
      HStack {
        label.fixedSize()
        Spacer()
        menu.fixedSize()
      }
      VStack(alignment: .leading, spacing: PaneInteriorMetrics.compactSpacing) {
        label
        menu
      }
      .frame(maxWidth: .infinity, alignment: .leading)
    }
    .padding(.horizontal, PaneInteriorMetrics.cardPadding)
    .padding(.vertical, PaneInteriorMetrics.rowVerticalPadding)
    .background(style.canvas, in: RoundedRectangle(cornerRadius: PaneInteriorMetrics.cardRadius))
  }

  private var label: some View { Text(title).font(style.bodyFont).foregroundStyle(style.ink) }

  private var menu: some View {
    Menu {
      items
    } label: {
      HStack(spacing: AgentComposerMetrics.chipSpacing) {
        Text(value).font(style.bodyFont).foregroundStyle(style.ink).lineLimit(1)
        Image(systemName: "chevron.up.chevron.down")
          .font(.system(size: AgentComposerMetrics.chevronSize))
          .foregroundStyle(style.secondary)
      }
    }
    .composerMenuStyle()
    .accessibilityLabel(title)
    .accessibilityValue(value)
    .accessibilityIdentifier(identifier)
  }
}
