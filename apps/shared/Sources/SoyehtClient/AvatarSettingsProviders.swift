import SwiftUI

/// How the avatar hears: the engines of the dictation catalogue, the language of the chosen one.
struct AvatarHearingSection: View {
  let model: AvatarSettingsModel
  let style: AgentConversationStyle

  var body: some View {
    AvatarSettingsGroup(title: "Hearing", style: style) {
      ForEach(model.hearingChoices) { row in
        AvatarProviderRowView(
          row: row, selected: row.id == model.hearingId, style: style,
          identifier: "avatar-hearing-\(row.id)", choose: { model.chooseHearing(row.id) })
      }
      Text(AvatarSettingsText.moreChoices)
        .font(style.captionFont).foregroundStyle(style.muted)
      if !model.hearingLanguages.isEmpty {
        AvatarMenuRow(
          title: "Language", value: model.hearingLanguage.title, style: style,
          identifier: "avatar-hearing-language"
        ) {
          ForEach(model.hearingLanguages) { language in
            Button(language.title) { model.chooseHearingLanguage(language) }
          }
        }
      }
    }
  }
}

/// How the avatar speaks: the providers of the voice catalogue, the voice, and a test button.
struct AvatarVoiceSection: View {
  let model: AvatarSettingsModel
  let style: AgentConversationStyle

  var body: some View {
    AvatarSettingsGroup(title: "Voice", style: style) {
      ForEach(model.voiceChoices) { row in
        AvatarProviderRowView(
          row: row, selected: row.id == model.voiceProviderId, style: style,
          identifier: "avatar-voice-\(row.id)", choose: { model.chooseVoiceProvider(row.id) })
      }
      Text(AvatarSettingsText.moreChoices)
        .font(style.captionFont).foregroundStyle(style.muted)
      if !model.voices.isEmpty {
        AvatarMenuRow(
          title: "Voice", value: model.voiceName ?? "Default", style: style,
          identifier: "avatar-voice-choice"
        ) {
          ForEach(model.voices) { voice in
            Button("\(voice.name) · \(voice.language)") { model.voiceId = voice.id }
          }
        }
      }
      HStack(spacing: PaneInteriorMetrics.rowSpacing) {
        Button(model.voiceTest.isSpeaking ? "Stop" : "Test voice") { model.toggleVoiceTest() }
          .buttonStyle(PanePillButtonStyle(.secondary, style: style))
          .accessibilityIdentifier("avatar-voice-test")
        if case .failed(let reason) = model.voiceTest.state {
          Text(reason).font(style.captionFont).foregroundStyle(style.danger)
        }
      }
    }
  }
}

/// One provider the person can use: pick it, and see what it receives before the first use. A
/// provider that stopped working (a model removed, a key gone) stays on the list while it is the
/// chosen one, with what it needs.
struct AvatarProviderRowView: View {
  let row: AvatarProviderRow
  let selected: Bool
  let style: AgentConversationStyle
  let identifier: String
  let choose: () -> Void

  var body: some View {
    VStack(alignment: .leading, spacing: PaneInteriorMetrics.compactSpacing) {
      Button(action: choose) {
        HStack(alignment: .top, spacing: PaneInteriorMetrics.rowSpacing) {
          Image(systemName: selected ? "largecircle.fill.circle" : "circle")
            .foregroundStyle(selected ? style.accent : style.secondary)
          VStack(alignment: .leading, spacing: PaneInteriorMetrics.tightSpacing) {
            Text(row.name).font(style.bodyFont).foregroundStyle(style.ink)
            Text(row.summary).font(style.captionFont).foregroundStyle(style.secondary)
          }
          .opacity(row.isUsable ? 1 : PaneInteriorMetrics.disabledOpacity)
          Spacer(minLength: 0)
        }
        .contentShape(Rectangle())
      }
      .buttonStyle(.plain)
      .disabled(!row.isUsable)
      .accessibilityAddTraits(selected ? .isSelected : [])
      .accessibilityIdentifier(identifier)
      notes
    }
    .padding(PaneInteriorMetrics.cardPadding)
    .frame(maxWidth: .infinity, alignment: .leading)
    .background(style.canvas, in: RoundedRectangle(cornerRadius: PaneInteriorMetrics.cardRadius))
  }

  @ViewBuilder private var notes: some View {
    if let reason = row.unavailableReason {
      Text(reason).font(style.captionFont).foregroundStyle(style.secondary)
    }
    if let label = row.licenseLabel {
      Text(label).font(style.captionFont).foregroundStyle(style.warning)
    }
    if let disclosure = row.disclosure {
      Text(disclosure).font(style.captionFont).foregroundStyle(style.muted)
    }
    if row.unavailableReason == nil, row.needsModel {
      Text(AvatarSettingsText.modelNotReady).font(style.captionFont).foregroundStyle(style.secondary)
    }
  }
}
