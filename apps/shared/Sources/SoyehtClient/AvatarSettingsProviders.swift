import SwiftUI

/// How the avatar hears: the engines of the dictation catalogue, the language of the chosen one.
struct AvatarHearingSection: View {
  let model: AvatarSettingsModel
  let style: AgentConversationStyle

  var body: some View {
    AvatarSettingsGroup(title: "Hearing", style: style) {
      ForEach(model.hearingRows) { row in
        AvatarProviderRowView(
          row: row, selected: row.id == model.hearingId, style: style,
          installState: model.hearingModel(row.id), identifier: "avatar-hearing-\(row.id)",
          choose: { model.chooseHearing(row.id) }, install: { model.installHearing(row.id) })
      }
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
      ForEach(model.voiceRows) { row in
        AvatarProviderRowView(
          row: row, selected: row.id == model.voiceProviderId, style: style,
          installState: model.voiceModel(row.id), identifier: "avatar-voice-\(row.id)",
          choose: { model.chooseVoiceProvider(row.id) }, install: { model.installVoice(row.id) })
      }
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

/// One provider: pick it once it is ready, and see what it needs (an install, a key, a newer
/// device) and what it receives, before the first use.
struct AvatarProviderRowView: View {
  let row: AvatarProviderRow
  let selected: Bool
  let style: AgentConversationStyle
  let installState: DictationModelStore?
  let identifier: String
  let choose: () -> Void
  let install: () -> Void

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
    if row.unavailableReason == nil, let store = installState { installStatus(store) }
  }

  /// Nothing downloads before Install is pressed; once it is pressed, how far it got.
  @ViewBuilder private func installStatus(_ store: DictationModelStore) -> some View {
    switch store.phase {
    case .downloading(let fraction):
      ProgressView(value: fraction).tint(style.accent)
      note("Downloading \(Int((fraction * 100).rounded()))%")
    case .preparing:
      ProgressView().controlSize(.small).tint(style.accent)
      note("Preparing the model")
    case .failed(let reason):
      Text(reason).font(style.captionFont).foregroundStyle(style.danger)
      offer
    case .ready:
      note("Installed. Works offline.")
    case .notInstalled:
      if let size = row.installSize {
        note("Not installed. Download size: \(size).")
        offer
      }
    }
  }

  private var offer: some View {
    Button("Install", action: install)
      .buttonStyle(PanePillButtonStyle(.primary, style: style))
      .accessibilityIdentifier("\(identifier)-install")
  }

  private func note(_ text: String) -> some View {
    Text(text).font(style.captionFont).foregroundStyle(style.muted)
  }
}
