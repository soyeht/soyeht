import SoyehtProtocol
import SoyehtWatchRelay
import SwiftUI
import UniformTypeIdentifiers

#if os(iOS)
  import PhotosUI
#endif

/// The avatars of the library with their faces, the way in for a new picture, and the name.
struct AvatarPictureSection: View {
  let model: AvatarSettingsModel
  let style: AgentConversationStyle
  @State private var adding = false

  private var side: CGFloat { DesignTokens.Layout.avatarThumbnailSize }
  private var uploadOpen: Bool { adding || model.intake.picture != nil }

  private func closeUpload() {
    guard !model.intake.isWorking else { return }
    adding = false
    model.intake.discard()
  }

  var body: some View {
    AvatarSettingsGroup(title: "Picture", style: style) {
      LazyVGrid(
        columns: [GridItem(.adaptive(minimum: side), spacing: PaneInteriorMetrics.rowSpacing)],
        alignment: .leading, spacing: PaneInteriorMetrics.rowSpacing
      ) {
        ForEach(model.avatars, id: \.avatarId) { avatar in
          AvatarTile(
            title: avatar.name, face: model.face(of: avatar),
            selected: avatar.avatarId == model.selectedAvatarId, style: style
          ) {
            closeUpload()
            model.select(avatar)
          }
          .accessibilityIdentifier("avatar-tile-\(avatar.avatarId)")
        }
        AvatarTile(
          title: "Upload", face: nil, selected: uploadOpen, style: style, symbol: "plus"
        ) {
          if uploadOpen { closeUpload() } else { adding = true }
        }
        .accessibilityIdentifier("avatar-upload")
      }
      if uploadOpen { AvatarUploadForm(model: model, style: style) { adding = false } }
      if model.selectedAvatar != nil {
        VStack(alignment: .leading, spacing: PaneInteriorMetrics.tightSpacing) {
          Text("Name").font(style.captionFont).foregroundStyle(style.secondary)
          AvatarTextField(
            client: model.client, text: Binding(get: { model.name }, set: { model.name = $0 }),
            label: "Name", style: style, identifier: "avatar-name")
        }
      }
    }
  }
}

/// One avatar of the picker: its face, or its initial when this device has none.
struct AvatarTile: View {
  let title: String
  let face: CGImage?
  let selected: Bool
  let style: AgentConversationStyle
  var symbol: String?
  let action: () -> Void

  private var side: CGFloat { DesignTokens.Layout.avatarThumbnailSize }

  var body: some View {
    Button(action: action) {
      VStack(spacing: PaneInteriorMetrics.tightSpacing) {
        ZStack {
          RoundedRectangle(cornerRadius: PaneInteriorMetrics.cardRadius).fill(style.well)
          if let face {
            Image(decorative: face, scale: 1).resizable().scaledToFill()
          } else if let symbol {
            Image(systemName: symbol).foregroundStyle(style.secondary)
          } else {
            Text(String(title.prefix(1)).uppercased())
              .font(style.headingFont).foregroundStyle(style.secondary)
          }
        }
        .frame(width: side, height: side)
        .clipShape(RoundedRectangle(cornerRadius: PaneInteriorMetrics.cardRadius))
        .overlay {
          if selected {
            RoundedRectangle(cornerRadius: PaneInteriorMetrics.cardRadius)
              .stroke(style.accent, lineWidth: PaneInteriorMetrics.separatorWidth * 2)
          }
        }
        Text(title).font(style.captionFont).foregroundStyle(style.ink)
          .lineLimit(1).frame(width: side)
      }
      .contentShape(Rectangle())
    }
    .buttonStyle(.plain)
    .paletteFocusRing(RoundedRectangle(cornerRadius: PaneInteriorMetrics.cardRadius))
    .accessibilityLabel(title)
    .accessibilityAddTraits(selected ? .isSelected : [])
  }
}

/// A single line of text on a flat well.
struct AvatarTextField: View {
  /// The engine the screen is about: what is typed here goes to it or is read beside it.
  let client: EngineClient
  @Binding var text: String
  let label: String
  let style: AgentConversationStyle
  let identifier: String
  /// What is typed is hidden, and nothing about it is suggested or capitalized: an API key.
  var secret = false

  var body: some View {
    field
      .textFieldStyle(.plain)
      .font(style.bodyFont).foregroundStyle(style.ink)
      .padding(.horizontal, PaneInteriorMetrics.cardPadding)
      .padding(.vertical, PaneInteriorMetrics.rowVerticalPadding)
      .background(style.canvas, in: RoundedRectangle(cornerRadius: PaneInteriorMetrics.wellRadius))
      .accessibilityLabel(label)
      .accessibilityIdentifier(identifier)
  }

  @ViewBuilder private var field: some View {
    if secret {
      SecureField("", text: $text).keepsHostPathsOut(of: $text, for: client)
    } else {
      TextField("", text: $text).keepsHostPathsOut(of: $text, for: client)
    }
  }
}

/// "Upload a picture": choose a file (and, on the phone, from the photos), name it, add it.
struct AvatarUploadForm: View {
  let model: AvatarSettingsModel
  let style: AgentConversationStyle
  let close: () -> Void
  @State private var choosingFile = false
  #if os(iOS)
    @State private var photo: PhotosPickerItem?
  #endif

  private var intake: AvatarPictureIntake { model.intake }

  var body: some View {
    VStack(alignment: .leading, spacing: PaneInteriorMetrics.compactSpacing) {
      HStack(spacing: PaneInteriorMetrics.rowSpacing) {
        if let face = intake.face {
          Image(decorative: face, scale: 1).resizable().scaledToFill()
            .frame(
              width: DesignTokens.Layout.avatarThumbnailSize,
              height: DesignTokens.Layout.avatarThumbnailSize
            )
            .clipShape(RoundedRectangle(cornerRadius: PaneInteriorMetrics.cardRadius))
        }
        VStack(alignment: .leading, spacing: PaneInteriorMetrics.compactSpacing) {
          Button(intake.picture == nil ? "Choose a picture" : "Choose another") {
            choosingFile = true
          }
          .buttonStyle(PanePillButtonStyle(.secondary, style: style))
          .disabled(intake.isWorking)
          .accessibilityIdentifier("avatar-choose-file")
          #if os(iOS)
            PhotosPicker(selection: $photo, matching: .images) { Text("Choose from Photos") }
              .buttonStyle(PanePillButtonStyle(.secondary, style: style))
              .disabled(intake.isWorking)
              .accessibilityIdentifier("avatar-choose-photo")
          #endif
        }
      }
      if intake.picture != nil {
        AvatarTextField(
          client: model.client, text: Binding(get: { intake.name }, set: { intake.name = $0 }),
          label: "Name of the new avatar",
          style: style, identifier: "avatar-new-name")
        Button("Add to library") {
          Task {
            await model.addPicture()
            if intake.picture == nil { close() }
          }
        }
        .buttonStyle(PanePillButtonStyle(.primary, style: style))
        .disabled(!intake.canAdd)
        .accessibilityIdentifier("avatar-add")
        if let blocker = intake.blocker {
          Text(blocker).font(style.captionFont).foregroundStyle(style.secondary)
        }
      }
      if let failure = intake.failure {
        Text(failure).font(style.captionFont).foregroundStyle(style.danger)
      }
      Text(
        "The picture is kept by your Soyeht engine. You are responsible for the likeness of "
          + "whoever it shows."
      )
      .font(style.captionFont).foregroundStyle(style.secondary)
    }
    .settingsCard(style: style)
    .fileImporter(isPresented: $choosingFile, allowedContentTypes: [.image]) { result in
      if case .success(let url) = result { Task { await intake.choose(contentsOf: url) } }
    }
    #if os(iOS)
      .onChange(of: photo) { _, item in
        guard let item else { return }
        Task {
          do {
            if let data = try await item.loadTransferable(type: Data.self) {
              await intake.choose(data: data)
            }
          } catch {
            if !intake.isWorking { intake.fail("That photo could not be read.") }
          }
          photo = nil
        }
      }
    #endif
  }
}

/// The agent the avatar thinks with: its harness, and the model and effort that harness offers.
struct AvatarAgentSection: View {
  let model: AvatarSettingsModel
  let style: AgentConversationStyle

  var body: some View {
    AvatarSettingsGroup(title: "Agent", style: style) {
      AvatarMenuRow(
        title: "Thinks with", value: model.harnessName ?? "Choose an agent", style: style,
        identifier: "avatar-harness"
      ) {
        ForEach(model.harnesses, id: \.id) { harness in
          Button(harness.name) { model.chooseHarness(harness.id) }
        }
      }
      if !model.models.isEmpty {
        AvatarMenuRow(
          title: "Model", value: model.modelName ?? "Default", style: style,
          identifier: "avatar-model"
        ) {
          Button("Default") { model.modelId = "" }
          ForEach(model.models, id: \.id) { choice in
            Button(choice.name) { model.modelId = choice.id }
          }
        }
      }
      if !model.efforts.isEmpty {
        AvatarMenuRow(
          title: "Effort", value: model.effortName ?? "Default", style: style,
          identifier: "avatar-effort"
        ) {
          Button("Default") { model.effortId = "" }
          ForEach(model.efforts, id: \.value) { choice in
            Button(choice.name) { model.effortId = choice.value }
          }
        }
      }
      if model.hasBinding {
        Text(HarnessSwitchModel.handoverExplanation)
          .font(style.captionFont).foregroundStyle(style.secondary)
      }
    }
  }
}

/// The persona: how the avatar speaks and what the person asks of it.
struct AvatarPersonaSection: View {
  let model: AvatarSettingsModel
  let style: AgentConversationStyle

  private var persona: Binding<String> {
    Binding(get: { model.persona }, set: { model.persona = $0 })
  }

  var body: some View {
    AvatarSettingsGroup(title: "Persona", style: style) {
      TextEditor(text: persona)
        .keepsHostPathsOut(of: persona, for: model.client)
        .scrollContentBackground(.hidden)
        .font(style.bodyFont).foregroundStyle(style.ink)
        .frame(minHeight: DesignTokens.Layout.avatarThumbnailSize * 2)
        .padding(PaneInteriorMetrics.compactSpacing)
        .background(
          style.canvas, in: RoundedRectangle(cornerRadius: PaneInteriorMetrics.wellRadius)
        )
        .accessibilityLabel("Persona")
        .accessibilityIdentifier("avatar-persona")
      HStack {
        Text("\(WatchText.length(model.persona)) of \(ProtocolLimits.avatarPersonaChars)")
          .font(style.captionFont).foregroundStyle(style.secondary)
        Spacer()
        if !model.personaIsSuggestion {
          Button("Use the suggested text") { model.useSuggestedPersona() }
            .buttonStyle(PanePillButtonStyle(.secondary, style: style))
            .accessibilityIdentifier("avatar-persona-suggestion")
        }
      }
    }
  }
}
