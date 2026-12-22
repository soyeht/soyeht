import SwiftUI

/// Making the face of the avatar from its picture (contract 19 sections 9 to 11): what is going on
/// or what stops it, one button for what to do next, how far the job has gone, and the image
/// service with its address and model under "Advanced". Flat, palette roles only.
struct AvatarFaceSection: View {
  let model: AvatarFaceModel
  let style: AgentConversationStyle

  var body: some View {
    let state = model.state
    AvatarSettingsGroup(title: "Face", style: style) {
      VStack(alignment: .leading, spacing: PaneInteriorMetrics.compactSpacing) {
        Text(state.caption).font(style.bodyFont).foregroundStyle(style.ink)
          .accessibilityIdentifier("avatar-face-caption")
        if let step = state.progress, step.total > 0 {
          ProgressView(value: Double(step.done), total: Double(step.total))
            .tint(style.accent)
            .accessibilityIdentifier("avatar-face-progress")
        }
        if let failure = model.failure {
          Text(failure).font(style.captionFont).foregroundStyle(style.danger)
            .accessibilityIdentifier("avatar-face-failure")
        }
        if let title = state.button {
          Button(title) { Task { await model.perform() } }
            .buttonStyle(PanePillButtonStyle(.primary, style: style))
            .disabled(!state.enabled)
            .accessibilityIdentifier("avatar-face-action")
        }
      }
      .settingsCard(style: style)
      if !model.providers.isEmpty { AvatarFaceProviderCard(model: model, style: style) }
    }
  }
}

/// The image service that edits the picture: a menu of the engine's catalogue, what it receives, the
/// key it needs, and the address and model it starts with. Its fields sit on the face, as the
/// name's does: a field is a well, and a well on a card of the same canvas cannot be seen.
struct AvatarFaceProviderCard: View {
  let model: AvatarFaceModel
  let style: AgentConversationStyle

  var body: some View {
    VStack(alignment: .leading, spacing: PaneInteriorMetrics.compactSpacing) {
      AvatarMenuRow(
        title: AvatarFaceState.imageService, value: model.provider?.name ?? "Choose one",
        style: style,
        identifier: "avatar-face-provider"
      ) {
        ForEach(model.providers, id: \.id) { provider in
          Button(provider.name) { model.choose(provider) }
        }
      }
      if let provider = model.provider {
        Text(provider.summary).font(style.captionFont).foregroundStyle(style.secondary)
          .fixedSize(horizontal: false, vertical: true)
      }
      if let disclosure = model.disclosure {
        Text(disclosure).font(style.captionFont).foregroundStyle(style.secondary)
          .fixedSize(horizontal: false, vertical: true)
          .accessibilityIdentifier("avatar-face-disclosure")
      }
      if model.needsKey { AvatarFaceKeyRow(model: model, style: style) }
      AvatarFaceAdvancedToggle(model: model, style: style)
      if model.advancedOpen { AvatarFaceAdvanced(model: model, style: style) }
    }
  }
}

/// The key of a service that needs one: typed into a hidden field, sent to the engine, and
/// forgotten. What stays is whether the engine holds it.
struct AvatarFaceKeyRow: View {
  let model: AvatarFaceModel
  let style: AgentConversationStyle

  var body: some View {
    VStack(alignment: .leading, spacing: PaneInteriorMetrics.tightSpacing) {
      Text(model.hasKey ? AvatarFaceState.keyStored : AvatarFaceState.keyAsked)
        .font(style.captionFont).foregroundStyle(style.secondary)
        .accessibilityIdentifier("avatar-face-key-state")
      AvatarTextField(
        client: model.client, text: Binding(get: { model.keyText }, set: { model.keyText = $0 }),
        label: "Key",
        style: style, identifier: "avatar-face-key", secret: true
      )
      .id(model.keyFieldGeneration)
      HStack(spacing: PaneInteriorMetrics.rowSpacing) {
        Button(AvatarFaceState.saveKey) { Task { await model.saveKey() } }
          .buttonStyle(PanePillButtonStyle(.secondary, style: style))
          .disabled(!model.canSaveKey)
          .accessibilityIdentifier("avatar-face-key-save")
        if model.hasKey {
          Button(AvatarFaceState.removeKey) { Task { await model.clearKey() } }
            .buttonStyle(PanePillButtonStyle(.secondary, style: style))
            .disabled(model.busy)
            .accessibilityIdentifier("avatar-face-key-clear")
        }
      }
    }
  }
}

/// The address and the model the service starts with, filled in; a change is the person's own.
struct AvatarFaceAdvanced: View {
  let model: AvatarFaceModel
  let style: AgentConversationStyle

  var body: some View {
    VStack(alignment: .leading, spacing: PaneInteriorMetrics.tightSpacing) {
      Text(AvatarFaceState.address).font(style.captionFont).foregroundStyle(style.secondary)
      AvatarTextField(
        client: model.client,
        text: Binding(get: { model.endpointShown }, set: { model.endpoint = $0 }),
        label: "Address of the image service", style: style, identifier: "avatar-face-endpoint")
      if model.provider?.takesModel == true {
        Text(AvatarFaceState.model).font(style.captionFont).foregroundStyle(style.secondary)
        AvatarTextField(
          client: model.client,
          text: Binding(get: { model.modelShown }, set: { model.modelName = $0 }),
          label: "Model of the image service", style: style, identifier: "avatar-face-model")
      }
    }
    .padding(.top, PaneInteriorMetrics.tightSpacing)
  }
}

/// "Advanced": opens the address and the model of the service.
struct AvatarFaceAdvancedToggle: View {
  let model: AvatarFaceModel
  let style: AgentConversationStyle

  var body: some View {
    Button {
      model.advancedOpen.toggle()
    } label: {
      HStack(spacing: PaneInteriorMetrics.tightSpacing) {
        Image(systemName: model.advancedOpen ? "chevron.down" : "chevron.right")
        Text(AvatarFaceState.advanced)
      }
      .font(style.controlFont).foregroundStyle(style.secondary)
    }
    .buttonStyle(.plain)
    .accessibilityAddTraits(model.advancedOpen ? .isSelected : [])
    .accessibilityIdentifier("avatar-face-advanced")
  }
}
