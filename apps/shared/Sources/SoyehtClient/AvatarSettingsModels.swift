import SwiftUI

/// The on-device models of the avatar: the ones that hear, the voices, and the two that let it
/// talk in turns. Each is opt-in: nothing downloads before the person presses Install, and the
/// row says the size, the license and what it needs. The same install step as the dictation
/// engines in Preferences.
struct AvatarModelsSection: View {
  let model: AvatarSettingsModel
  let style: AgentConversationStyle

  var body: some View {
    AvatarSettingsGroup(title: "On-device models", style: style) {
      Text(AvatarSettingsText.modelsIntro)
        .font(style.captionFont).foregroundStyle(style.muted)
      ForEach(model.modelEntries) { entry in
        AvatarModelRow(entry: entry, style: style)
      }
    }
  }
}

struct AvatarModelRow: View {
  let entry: AvatarModelEntry
  let style: AgentConversationStyle

  var body: some View {
    VStack(alignment: .leading, spacing: PaneInteriorMetrics.compactSpacing) {
      VStack(alignment: .leading, spacing: PaneInteriorMetrics.tightSpacing) {
        Text("\(entry.role.rawValue) · \(entry.name)")
          .font(style.bodyFont).foregroundStyle(style.ink)
        Text(entry.summary).font(style.captionFont).foregroundStyle(style.secondary)
        if let label = entry.licenseLabel {
          Text(label).font(style.captionFont).foregroundStyle(style.warning)
        }
      }
      DictationModelStatus(
        info: entry.info, store: entry.store, style: style, actions: entry.actions)
    }
    .padding(PaneInteriorMetrics.cardPadding)
    .frame(maxWidth: .infinity, alignment: .leading)
    .background(style.canvas, in: RoundedRectangle(cornerRadius: PaneInteriorMetrics.cardRadius))
    .accessibilityElement(children: .contain)
    .accessibilityIdentifier("avatar-model-\(entry.id)")
  }
}

/// The cloud providers the person added, and the form for another. Someone else's computer:
/// the row says what it receives, and the key stays in this device's keychain.
struct AvatarCloudSection: View {
  let model: AvatarSettingsModel
  let style: AgentConversationStyle
  @State private var form = CloudSpeechForm()
  @State private var adding = false

  private var store: CloudSpeechStore { model.cloud }

  var body: some View {
    AvatarSettingsGroup(title: "Cloud providers", style: style) {
      Text(AvatarSettingsText.cloudIntro).font(style.captionFont).foregroundStyle(style.muted)
      ForEach(store.configurations) { configuration in
        AvatarCloudRow(configuration: configuration, store: store, style: style)
      }
      if adding {
        AvatarCloudForm(form: $form, style: style, failure: store.failure) {
          if store.add(form) != nil {
            form = CloudSpeechForm()
            adding = false
          }
        } cancel: {
          form = CloudSpeechForm()
          adding = false
        }
      } else {
        if let failure = store.failure { Text(failure).font(style.captionFont).foregroundStyle(style.danger) }
        Button("Add a provider") { adding = true }
          .buttonStyle(PanePillButtonStyle(.secondary, style: style))
          .accessibilityIdentifier("avatar-cloud-add")
      }
    }
  }
}

struct AvatarCloudRow: View {
  let configuration: CloudSpeechConfiguration
  let store: CloudSpeechStore
  let style: AgentConversationStyle

  private var offers: String {
    switch (configuration.transcribes, configuration.speaks) {
    case (true, true): "Hears and speaks"
    case (true, false): "Hears"
    default: "Speaks"
    }
  }

  var body: some View {
    VStack(alignment: .leading, spacing: PaneInteriorMetrics.compactSpacing) {
      Text(configuration.name).font(style.bodyFont).foregroundStyle(style.ink)
      Text("\(offers) through \(configuration.host)")
        .font(style.captionFont).foregroundStyle(style.secondary)
      Text(keyNote).font(style.captionFont).foregroundStyle(style.muted)
      if let problem = configuration.problem {
        Text(problem).font(style.captionFont).foregroundStyle(style.danger)
      }
      results
      HStack(spacing: PaneInteriorMetrics.rowSpacing) {
        Button(store.checks[configuration.id] == .running ? "Testing…" : "Test") {
          Task { await store.check(configuration.id) }
        }
        .buttonStyle(PanePillButtonStyle(.secondary, style: style))
        .disabled(store.checks[configuration.id] == .running)
        .accessibilityIdentifier("avatar-cloud-test-\(configuration.id)")
        Button("Remove") { store.remove(configuration.id) }
          .buttonStyle(PanePillButtonStyle(.destructive, style: style))
          .accessibilityIdentifier("avatar-cloud-remove-\(configuration.id)")
      }
    }
    .padding(PaneInteriorMetrics.cardPadding)
    .frame(maxWidth: .infinity, alignment: .leading)
    .background(style.canvas, in: RoundedRectangle(cornerRadius: PaneInteriorMetrics.cardRadius))
    .accessibilityElement(children: .contain)
    .accessibilityIdentifier("avatar-cloud-\(configuration.id)")
  }

  private var keyNote: String {
    guard configuration.requiresKey else { return "Takes no key." }
    return store.hasKey(configuration.id)
      ? "Key saved on this device." : "No key saved. Remove it and add it again with its key."
  }

  @ViewBuilder private var results: some View {
    if case .finished(let lines) = store.checks[configuration.id] {
      ForEach(lines, id: \.what) { line in
        if let problem = line.problem {
          Text("\(line.what): \(problem)").font(style.captionFont).foregroundStyle(style.danger)
        } else {
          Text("\(line.what) works.").font(style.captionFont).foregroundStyle(style.muted)
        }
      }
    }
  }
}

/// What the person types to add a provider. The key field hides what is typed, and the form is
/// emptied once the provider is kept.
struct AvatarCloudForm: View {
  @Binding var form: CloudSpeechForm
  let style: AgentConversationStyle
  let failure: String?
  let add: () -> Void
  let cancel: () -> Void

  var body: some View {
    VStack(alignment: .leading, spacing: PaneInteriorMetrics.compactSpacing) {
      field("Name", $form.name, "avatar-cloud-name")
      field("Address, for example https://api.example.com/v1", $form.address, "avatar-cloud-address")
      field("Model that hears (leave empty if none)", $form.hearingModel, "avatar-cloud-hearing")
      field("Model that speaks (leave empty if none)", $form.speechModel, "avatar-cloud-speech")
      field("Voices, separated by commas", $form.voices, "avatar-cloud-voices")
      Toggle("The server needs a key", isOn: $form.requiresKey)
        .tint(style.accent).font(style.bodyFont).foregroundStyle(style.ink)
        .accessibilityIdentifier("avatar-cloud-requires-key")
      if form.requiresKey {
        AvatarTextField(
          text: $form.key, label: "API key", style: style, identifier: "avatar-cloud-key",
          secret: true)
        Text(AvatarSettingsText.keyStays).font(style.captionFont).foregroundStyle(style.muted)
      }
      if let failure { Text(failure).font(style.captionFont).foregroundStyle(style.danger) }
      HStack(spacing: PaneInteriorMetrics.rowSpacing) {
        Button("Cancel", action: cancel)
          .buttonStyle(PanePillButtonStyle(.secondary, style: style))
          .accessibilityIdentifier("avatar-cloud-cancel")
        Button("Add provider", action: add)
          .buttonStyle(PanePillButtonStyle(.primary, style: style))
          .accessibilityIdentifier("avatar-cloud-submit")
      }
    }
    .padding(PaneInteriorMetrics.cardPadding)
    .frame(maxWidth: .infinity, alignment: .leading)
    .background(style.canvas, in: RoundedRectangle(cornerRadius: PaneInteriorMetrics.cardRadius))
  }

  private func field(_ label: String, _ text: Binding<String>, _ identifier: String)
    -> some View
  {
    AvatarTextField(text: text, label: label, style: style, identifier: identifier)
  }
}
