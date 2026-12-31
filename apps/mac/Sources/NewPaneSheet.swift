import AppKit
import SoyehtClient
import SoyehtProtocol
import SwiftUI

struct NewPaneSheet: View {
  @Bindable var client: EngineClient
  let workspaceId: String?
  /// The workspace the new pane must join (a split's), else the folder's workspace.
  let slotWorkspaceId: String?
  /// Where the pane will be drawn, and the place a split holds for it: a terminal starts at the
  /// size it will have there.
  let room: NewTerminalRoom
  let slot: PaneLayoutProvisionalInsertion
  @Binding var mode: PaneMode
  let onCancel: () -> Void
  let onCreated: (String, PaneLayoutKind) -> Void
  @State private var form = NewPaneForm()
  @State private var showsAgentPicker = false
  @State private var submitting = false
  /// The person asked for the pane while it could not be made.
  @State private var refused = false
  @State private var promptWidth = Double.infinity
  @FocusState private var promptFocused: Bool
  /// The prompt takes the keyboard when it first appears, and after the person asks for an agent here:
  /// not when it is drawn again while they type in a pane beside the form.
  @State private var asksForPrompt = true
  @Environment(PaneMenuAvailability.self) private var menu

  /// The form with the kind the mode switch shows.
  private var current: NewPaneForm {
    var value = form
    value.kind = NewPaneKind(mode: mode)
    value.workspaceId = slotWorkspaceId
    return value
  }
  private var refusal: String? {
    current.refusal(
      harnesses: client.harnesses, engineAnswers: menu.engineAnswers,
      choosesFolders: client.sharesHostFiles, submitting: submitting)
  }
  private var canCreate: Bool { !submitting && refusal == nil }
  private var catalogue: AgentCatalogue? { client.agentCatalogues[form.harness] }
  private var effortOption: ConfigOption? { client.effortOption(harness: form.harness) }
  private var hintRoom: Double? { NewPanePromptLayout.shortcutHintRoom(fieldWidth: promptWidth) }

  var body: some View {
    VStack(spacing: MacTheme.Space.x8) {
      HStack(spacing: MacTheme.Space.x7) {
        Circle().fill(MacTheme.muted).frame(width: 7, height: 7)
        Text("new pane").font(MacTheme.mono(MacTheme.TypeScale.small, weight: .bold))
          .foregroundStyle(MacTheme.secondary)
        Spacer()
        Image(systemName: "rectangle.split.2x1").accessibilityHidden(true)
        Image(systemName: "rectangle.split.1x2").accessibilityHidden(true)
        Button(action: onCancel) {
          Image(systemName: "xmark")
        }
        .help("Close new pane")
        .accessibilityLabel("Close new pane")
        .disabled(submitting)
      }
      .font(MacTheme.ui(MacTheme.TypeScale.control)).foregroundStyle(MacTheme.secondary)
      .padding(.horizontal, MacTheme.Space.x12)
      .frame(height: PaneLayoutContentMetrics.newPaneHeaderHeight)
      .background(MacTheme.well, in: Capsule())

      ScrollView(.vertical, showsIndicators: true) {
        VStack(spacing: PaneLayoutContentMetrics.newPaneSectionSpacing) {
          Text("What do you want to do?")
            .font(MacTheme.ui(MacTheme.TypeScale.heading, weight: .bold))
            .frame(height: PaneLayoutContentMetrics.newPaneHeadingHeight)
          VStack(spacing: 0) {
            if mode == .agent {
              ZStack(alignment: .topLeading) {
                TextField("", text: $form.prompt, axis: .vertical)
                  .textFieldStyle(.plain)
                  .lineLimit(1...4)
                  .font(MacTheme.ui(MacTheme.TypeScale.body))
                  .foregroundStyle(MacTheme.ink)
                  .focused($promptFocused)
                  .onAppear {
                    if asksForPrompt { promptFocused = true }
                    asksForPrompt = false
                  }
                  // Return creates the pane, as it sends in the agent's own composer.
                  .onSubmit(create)
                  .padding(.trailing, hintRoom ?? 0)
                  .keepsHostPathsOut(of: $form.prompt, for: client)
                  .accessibilityLabel("Ask anything")
                  .accessibilityHint("Type the first message for the new agent")
                if form.prompt.isEmpty {
                  Text("Ask anything. Choose a directory and an agent below.")
                    .font(MacTheme.ui(MacTheme.TypeScale.body))
                    .foregroundStyle(MacTheme.muted)
                    .padding(.trailing, hintRoom ?? 0)
                    .allowsHitTesting(false)
                    .accessibilityHidden(true)
                }
                HStack {
                  Spacer()
                  Button("⌘⇧C") { promptFocused = true }
                    .buttonStyle(.plain)
                    .overlayShortcut(EditorShortcut(key: "c", shift: true)) { promptFocused = true }
                    .font(MacTheme.ui(MacTheme.TypeScale.small, weight: .semibold))
                    .foregroundStyle(MacTheme.muted)
                    .accessibilityLabel("Focus new agent message")
                    // Not drawn where it does not fit; its shortcut still works.
                    .opacity(hintRoom == nil ? 0 : 1)
                    .allowsHitTesting(hintRoom != nil)
                }
              }
              .onGeometryChange(for: Double.self) {
                Double($0.size.width)
              } action: {
                promptWidth = $0
              }
              .contentShape(Rectangle())
              .onTapGesture { promptFocused = true }
            } else {
              HStack(alignment: .top) {
                // Why it cannot open is `refusal`, under the form.
                Text(TerminalHarnessModel.summary(client.harnesses, chosen: form.terminalHarness))
                  .font(MacTheme.ui(MacTheme.TypeScale.body))
                  .foregroundStyle(MacTheme.muted)
                Spacer()
              }
              Spacer()
            }
            HStack(spacing: MacTheme.Space.x8) {
              Button(action: chooseDirectory) {
                Image(systemName: "plus")
                  .font(.system(size: PaneLayoutContentMetrics.newPaneAddGlyphSize))
              }
              .help(directoryHelp)
              .accessibilityLabel(directoryHelp)
              .disabled(!client.sharesHostFiles)
              if mode == .agent {
                Button {
                  showsAgentPicker.toggle()
                } label: {
                  choiceChip(
                    systemImage: "cpu",
                    title: current.agentLabel(
                      harnesses: client.harnesses, catalogue: catalogue),
                    detail: form.effort.capitalized)
                }
                .popover(isPresented: $showsAgentPicker, arrowEdge: .bottom) {
                  agentPicker.ignoresStrayKeys()
                }
              } else {
                terminalHarnessPicker
              }
              Spacer()
              // A narrow pane has no room for the hint beside the choices.
              ViewThatFits(in: .horizontal) {
                Text("⌘⇧Enter")
                  .font(MacTheme.ui(MacTheme.TypeScale.small, weight: .semibold))
                  .foregroundStyle(MacTheme.muted).fixedSize()
                EmptyView()
              }
              Button(action: create) {
                PaneSendButtonLabel.mac
              }
              .buttonStyle(.plain)
              .disabled(!canCreate)
              .accessibilityLabel(mode == .agent ? "Open an agent" : "Open a terminal")
              .overlayShortcut(EditorShortcut(key: "\r", shift: true), action: create)
            }
          }
          .padding(EdgeInsets(top: 14, leading: 16, bottom: 12, trailing: 16))
          .frame(maxWidth: .infinity)
          .frame(height: PaneLayoutContentMetrics.newPaneFormHeight)
          .paneCard(radius: PaneInteriorMetrics.composerRadius)

          metadata
            .frame(height: PaneLayoutContentMetrics.newPaneMetadataHeight)
          if let refusal {
            Text(refusal).font(MacTheme.ui(MacTheme.TypeScale.small))
              .foregroundStyle(refused ? MacTheme.danger : MacTheme.muted)
          }
          ViewThatFits(in: .horizontal) {
            modeSwitch(horizontal: true)
            modeSwitch(horizontal: false)
          }
          .overlayShortcut(NewPaneForm.modeSwitchShortcut) { toggleMode() }
          .frame(
            maxWidth: .infinity,
            minHeight: PaneLayoutContentMetrics.newPaneCompactFooterHeight,
            alignment: .topLeading)
        }
        .padding(.vertical, PaneLayoutContentMetrics.newPaneBodyVerticalInset)
        .frame(maxWidth: .infinity)
        .forceEnclosingOverlayScrollers()
      }
      .scrollBounceBehavior(.basedOnSize)
      .background(MacTheme.face, in: RoundedRectangle(cornerRadius: MacTheme.Radius.control))
    }
    .padding(PaneLayoutContentMetrics.paneCardInset)
    .paneShell()
    .onAppear {
      client.refreshHarnesses(rescan: true)
      selectFirstHarness()
      selectWorkspaceDirectory()
    }
    // Not from the task of `create`: a form that is gone must not unlock the next one.
    .onChange(of: submitting) { _, creating in menu.setNewPaneCreating(creating) }
    .onDisappear { menu.setNewPaneCreating(false) }
    .overlayReturn(action: create)
    .onChange(of: refusal) { _, _ in refused = false }
    .onChange(of: HarnessPickerModel.availabilityKeys(client.harnesses)) { _, _ in
      selectFirstHarness()
    }
    .onChange(of: showsAgentPicker) { _, shown in
      if shown {
        client.refreshHarnesses(rescan: true)
      } else if current.kind.returnsFocusToPromptAfterPopover {
        // Closing the picker (Escape or a click away) must not leave the keyboard to the tab strip.
        promptFocused = true
      }
    }
    .onChange(of: form.availableHarness(in: client.harnesses)) { _, value in
      if let value { client.refreshCatalogue(harness: value) }
    }
  }

  @ViewBuilder private func modeSwitch(horizontal: Bool) -> some View {
    let title = mode == .agent ? "Open a terminal" : "Open an agent"
    let content = Group {
      Text(mode == .agent ? "Prefer the command line?" : "Prefer a structured agent?")
        .font(MacTheme.ui(MacTheme.TypeScale.caption, weight: .semibold))
        .foregroundStyle(MacTheme.muted)
      Button {
        toggleMode()
        showsAgentPicker = mode == .agent
      } label: {
        Label(title, systemImage: mode == .agent ? "terminal" : "cpu")
      }
      .buttonStyle(.paneSecondary)
      .disabled(submitting)
      .help("\(title) (⌘⇧M)")
    }
    if horizontal {
      HStack(spacing: MacTheme.Space.x10) { content }
    } else {
      VStack(alignment: .leading, spacing: MacTheme.Space.x8) { content }
    }
  }

  /// The shortcut goes on to the message; the button opens the list of agents first.
  private func toggleMode() {
    guard !submitting else { return }
    mode = mode == .agent ? .terminal : .agent
    if mode == .agent {
      asksForPrompt = true
    } else {
      showsAgentPicker = false
      promptFocused = false
    }
  }

  private var metadata: some View {
    HStack(spacing: MacTheme.Space.x8) {
      Button(action: chooseDirectory) {
        Label(
          form.directory.isEmpty ? "Project" : WorkspaceFolderPolicy.name(of: form.directory),
          systemImage: "folder"
        )
        .lineLimit(1)
      }
      .help(directoryHelp).disabled(!client.sharesHostFiles)
      .layoutPriority(1)
      Label(client.sharesHostFiles ? "Local" : "Remote", systemImage: "desktopcomputer")
        .fixedSize()
      Spacer()
      if mode == .agent {
        Menu {
          PermissionModeChoices(
            modes: permissionModes, selection: $form.permissionMode, preferred: preferredMode)
        } label: {
          Label(
            PermissionModeChoices.title(
              modes: permissionModes, selection: form.permissionMode,
              preferred: preferredMode),
            systemImage: "checkmark.shield")
        }.menuStyle(.borderlessButton).fixedSize()
      }
    }
    .font(MacTheme.ui(MacTheme.TypeScale.control, weight: .semibold))
    .foregroundStyle(MacTheme.secondary)
    .frame(maxWidth: .infinity)
  }

  /// The chip under the message that names a choice and opens its picker.
  private func choiceChip(systemImage: String, title: String, detail: String = "") -> some View {
    HStack(spacing: MacTheme.Space.x6) {
      Image(systemName: systemImage)
      Text(title)
        .font(MacTheme.ui(MacTheme.TypeScale.caption, weight: .bold))
        .lineLimit(1)
      if !detail.isEmpty {
        Text("·").foregroundStyle(MacTheme.muted)
        Text(detail)
          .font(MacTheme.ui(MacTheme.TypeScale.caption, weight: .semibold))
          .foregroundStyle(MacTheme.secondary)
      }
      Image(systemName: "chevron.down")
        .font(.system(size: PaneLayoutContentMetrics.newPaneChevronGlyphSize))
        .foregroundStyle(MacTheme.muted)
    }
  }

  /// What the terminal runs: a plain shell, or a harness with its hooks.
  private var terminalHarnessPicker: some View {
    FloatingMenuPopover {
      choiceChip(
        systemImage: "terminal",
        title: TerminalHarnessModel.title(client.harnesses, chosen: form.terminalHarness))
    } choices: { dismiss in
      TerminalHarnessModel.choices(client.harnesses, chosen: form.terminalHarness).map { choice in
        FloatingMenuChoice(choice.title, selected: choice.selected) {
          form.terminalHarness = choice.id
          dismiss()
        }
      }
    }
    .accessibilityLabel(TerminalHarnessModel.controlLabel)
    .accessibilityValue(
      TerminalHarnessModel.title(client.harnesses, chosen: form.terminalHarness)
    )
    .accessibilityIdentifier("new-pane-terminal-harness")
  }

  private var agentPicker: some View {
    AgentHarnessPicker(
      client: client,
      harness: Binding(get: { form.harness }, set: { form.chooseHarness($0) }),
      model: $form.model, effort: $form.effort,
      catalogue: catalogue, effortOption: effortOption, excludingHarness: nil)
  }

  private var permissionModes: AgentPermissionModes? {
    catalogue.flatMap { AgentPermissionModes(options: $0.options) }
  }
  private var preferredMode: String? {
    client.defaultPermissionMode(harness: form.harness)
  }

  private func selectFirstHarness() {
    form.keepOrChooseHarness(in: client.harnesses, preferredId: client.preferredHarnessId)
  }

  private var directoryHelp: String {
    client.sharesHostFiles
      ? "Choose a directory" : ClientPolicy.machineFolderNotChoosable
  }

  private func chooseDirectory() {
    guard client.sharesHostFiles else { return }
    let panel = NSOpenPanel()
    panel.canChooseDirectories = true
    panel.canChooseFiles = false
    panel.allowsMultipleSelection = false
    panel.prompt = "Choose"
    panel.begin { response in
      if response == .OK, let url = panel.url { form.directory = url.standardizedFileURL.path }
    }
  }

  private func selectWorkspaceDirectory() {
    guard form.directory.isEmpty,
      let workspace = client.workspaces.first(where: { $0.workspaceId == workspaceId })
    else { return }
    form.directory = workspace.path
  }

  private func create() {
    guard canCreate else {
      if !submitting { refused = refusal != nil }
      return
    }
    let request = current
    submitting = true
    Task { @MainActor in
      do {
        let paneId = try await client.createPane(request, room: room, slot: slot)
        submitting = false
        onCreated(paneId, request.kind == .agent ? .agent : .terminal)
        if request.kind == .agent, !request.firstPrompt.isEmpty {
          client.sendFirstPrompt(paneId, text: request.firstPrompt)
        }
      } catch {
        submitting = false
        client.problem = error.localizedDescription
      }
    }
  }
}
