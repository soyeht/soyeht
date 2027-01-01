import SwiftUI

/// The avatar screen of one workspace, the same on the Mac sheet and the phone (ADR 0166 section
/// 3): title, the sections in the order of the design (picture, name, face, agent, hearing,
/// voice, persona), and the bar with Cancel and Save. A host presents it and dismisses it from the two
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
          AvatarFaceSection(model: model.face, style: style)
          AvatarAgentSection(model: model, style: style)
          AvatarHearingSection(model: model, style: style)
          AvatarVoiceSection(model: model, style: style)
          AvatarModelsSection(model: model, style: style)
          AvatarCloudSection(model: model, style: style)
          AvatarPersonaSection(model: model, style: style)
        }
        .padding(.horizontal, inset)
        .padding(.bottom, inset)
      }
      .disabled(model.isSaving)
      AvatarSettingsBar(model: model, style: style, close: close)
    }
    .background(style.face)
    .task {
      model.refresh()
      await model.face.refresh()
    }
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
  @State private var shown = true

  var body: some View {
    HStack(spacing: PaneInteriorMetrics.rowSpacing) {
      if let text = model.statusText {
        Text(text)
          .font(style.captionFont)
          .foregroundStyle(text == model.failure ? style.danger : style.secondary)
          .lineLimit(3)
          .accessibilityIdentifier("avatar-settings-status")
      }
      Spacer(minLength: 0)
      #if os(macOS)
        Button("Cancel", action: close)
          .buttonStyle(.floatingSecondary)
          .disabled(model.isSaving)
          .accessibilityIdentifier("avatar-settings-cancel")
        Button("Save", action: save)
          .buttonStyle(.floatingPrimary)
          .disabled(!model.canSave)
          .accessibilityIdentifier("avatar-settings-save")
      #else
        Button("Cancel", action: close)
          .buttonStyle(PanePillButtonStyle(.secondary, style: style))
          .disabled(model.isSaving)
          .accessibilityIdentifier("avatar-settings-cancel")
        Button("Save", action: save)
          .buttonStyle(PanePillButtonStyle(.primary, style: style))
          .disabled(!model.canSave)
          .accessibilityIdentifier("avatar-settings-save")
      #endif
    }
    .padding(PaneInteriorMetrics.cardPadding)
    .background(style.canvas)
    .onAppear { shown = true }
    .onDisappear { shown = false }
  }

  private func save() {
    Task { if await model.save(), shown { close() } }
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
        .font(style.controlFont.weight(.semibold)).foregroundStyle(style.secondary)
        .accessibilityAddTraits(.isHeader)
      content
    }
    .frame(maxWidth: .infinity, alignment: .leading)
  }
}

/// A label on the left and a menu on the right, on a well: the rows of the avatar screen.
struct AvatarMenuRow<Items: View>: View {
  let title: String
  let value: String
  let style: AgentConversationStyle
  let identifier: String
  @ViewBuilder let items: Items

  var body: some View {
    LabeledMenuRow(title: title, value: value, style: style, identifier: identifier) { items }
      .padding(.horizontal, PaneInteriorMetrics.cardPadding)
      .padding(.vertical, PaneInteriorMetrics.rowVerticalPadding)
      .settingsWell(style: style)
  }
}

extension View {
  /// A card of the settings screens: padded, as wide as its column, on the canvas well. The
  /// avatar screen's rows and the dictation Preferences' rows are drawn this way.
  func settingsCard(style: AgentConversationStyle) -> some View {
    padding(PaneInteriorMetrics.cardPadding)
      .frame(maxWidth: .infinity, alignment: .leading)
      .settingsWell(style: style)
  }

  /// The canvas a settings row sits on. On the Mac it is a field of the floating surface: a
  /// hairline and no inset (ADR 0191); the phone keeps its filled well.
  fileprivate func settingsWell(style: AgentConversationStyle) -> some View {
    background(style.canvas, in: RoundedRectangle(cornerRadius: PaneInteriorMetrics.cardRadius))
      #if os(macOS)
        .overlay {
          RoundedRectangle(cornerRadius: PaneInteriorMetrics.cardRadius)
          .strokeBorder(style.border, lineWidth: 1)
        }
      #endif
  }
}
