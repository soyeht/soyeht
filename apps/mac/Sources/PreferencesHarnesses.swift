import SoyehtClient
import SoyehtProtocol
import SwiftUI

struct PreferencesHarnesses: View {
  @Bindable var client: EngineClient
  @State private var showingEditor = false
  @State private var editingHarness: HarnessLaunch?
  @State private var pendingRemoval: HarnessLaunch?

  var body: some View {
    VStack(alignment: .leading, spacing: MacTheme.Space.x16) {
      header
      Text(
        "Each agent runs as an engine subprocess and communicates over ACP. A raw terminal remains available for every command-line agent."
      )
      .font(MacTheme.ui(MacTheme.TypeScale.caption))
      .foregroundStyle(MacTheme.secondary)
      .lineSpacing(4)
      if let issue = client.harnessEnvironmentIssue {
        let text = HarnessPickerModel.environmentIssueText(issue)
        Label(text, systemImage: "exclamationmark.triangle")
          .font(MacTheme.ui(MacTheme.TypeScale.caption, weight: .semibold))
          .foregroundStyle(MacTheme.warning)
          .accessibilityLabel("Agent setup: \(text)")
      }
      ScrollView {
        VStack(alignment: .leading, spacing: MacTheme.Space.x10) {
          HarnessRefreshFailureRow(client: client)
          // The settings stay beside the names while every row holds them whole; else they go
          // under the name in every row, so that nothing is cut and the columns stay aligned.
          ViewThatFits(in: .horizontal) {
            agentRows(wraps: false)
            agentRows(wraps: true)
          }
          HarnessListLoadRows(client: client)
          Text("Raw terminal")
            .font(MacTheme.ui(MacTheme.TypeScale.small, weight: .semibold))
            .foregroundStyle(MacTheme.secondary)
            .padding(.top, MacTheme.Space.x2)
          RawTerminalPreferenceRow(sharesHostFiles: client.sharesHostFiles)
        }
        .padding(.horizontal, MacTheme.Space.x4)
        .padding(.vertical, MacTheme.Space.x4)
      }
    }
    .padding(.vertical, MacTheme.Space.x16)
    .padding(.horizontal, MacTheme.Space.x24)
    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    .background(MacTheme.face, in: RoundedRectangle(cornerRadius: MacTheme.Radius.control))
    .onAppear { client.refreshCustomHarnesses() }
    .appSheet(isPresented: $showingEditor) {
      CustomHarnessEditor(
        client: client, original: editingHarness, isPresented: $showingEditor)
    }
    .questionSheet(
      pendingRemoval.map { .removingHarness(name: $0.name, about: $0.id) }
    ) { answer in
      if answer == .confirm { removePendingHarness() } else { pendingRemoval = nil }
    }
  }

  private func agentRows(wraps: Bool) -> some View {
    VStack(alignment: .leading, spacing: MacTheme.Space.x10) {
      ForEach(client.harnesses, id: \.id) { harness in
        HarnessPreferenceRow(
          harness: harness, catalogue: client.agentCatalogues[harness.id],
          isDefault: harness.id
            == HarnessPickerModel.defaultHarness(
              in: client.harnesses, preferredId: client.preferredHarnessId)?.id,
          customLaunch: client.customHarnesses.first { $0.id == harness.id },
          defaultMode: Binding(
            get: { client.defaultPermissionMode(harness: harness.id) },
            set: { setDefaultMode($0, harness: harness.id) }),
          makeDefault: { makeDefault(harness.id) },
          edit: edit, remove: { pendingRemoval = $0 }, wraps: wraps)
      }
    }
  }

  private func setDefaultMode(_ mode: String?, harness: String) {
    Task { @MainActor in
      do { try await client.setDefaultPermissionMode(mode, harness: harness) } catch {
        client.problem = error.localizedDescription
      }
    }
  }

  private func makeDefault(_ harnessId: String) {
    Task { @MainActor in
      do { try await client.setPreferredHarness(harnessId) } catch {
        client.problem = error.localizedDescription
      }
    }
  }

  private var header: some View {
    HStack(spacing: MacTheme.Space.x10) {
      Text("Agents").font(MacTheme.ui(MacTheme.TypeScale.heading, weight: .semibold))
      Spacer()
      Button {
        editingHarness = nil
        showingEditor = true
      } label: {
        Label("Add custom", systemImage: "plus")
      }
      .buttonStyle(.floatingSecondary)
      Button {
        client.refreshHarnesses(rescan: true)
      } label: {
        Label("Rescan", systemImage: "arrow.clockwise")
      }
      .buttonStyle(.floatingSecondary)
      .help("Read the login-shell environment again and refresh installed agents")
    }
  }

  private func edit(_ harness: HarnessLaunch) {
    editingHarness = harness
    showingEditor = true
  }

  private func removePendingHarness() {
    guard let harness = pendingRemoval else { return }
    pendingRemoval = nil
    Task {
      do { try await client.removeCustomHarness(harness.id) } catch {
        client.problem = error.localizedDescription
      }
    }
  }
}

private struct HarnessPreferenceRow: View {
  let harness: HarnessInfo
  let catalogue: AgentCatalogue?
  let isDefault: Bool
  let customLaunch: HarnessLaunch?
  /// The mode new panes of this harness start in; `nil` keeps the harness's own.
  @Binding var defaultMode: String?
  let makeDefault: () -> Void
  let edit: (HarnessLaunch) -> Void
  let remove: (HarnessLaunch) -> Void
  /// The settings go on a second line, under the name.
  let wraps: Bool
  @State private var showingStatus = false

  var body: some View {
    Group {
      if wraps {
        VStack(alignment: .leading, spacing: MacTheme.Space.x8) {
          HStack(spacing: MacTheme.Space.x10) {
            identity
            Spacer()
            status
            manageSlot
          }
          settings
        }
        .padding(.vertical, MacTheme.Space.x8)
      } else {
        HStack(spacing: MacTheme.Space.x10) {
          identity
          settings.frame(maxWidth: .infinity, alignment: .leading)
          status
          manageSlot
        }
      }
    }
    .preferenceRowSurface()
  }

  /// The model, the effort and the permission mode. A name that does not fit is cut at its tail.
  private var settings: some View {
    HStack(spacing: MacTheme.Space.x8) {
      PreferenceChip(icon: "cpu", text: modelLabel, opensMenu: false)
      PreferenceChip(icon: "gauge.with.dots.needle.50percent", text: effortLabel, opensMenu: false)
      FloatingMenuPopover {
        PreferenceChip(
          icon: "checkmark.shield",
          text: defaultMode == nil
            ? "Default"
            : PermissionModeChoices.title(
              modes: permissionModes, selection: defaultMode, preferred: nil))
      } choices: { dismiss in
        [
          FloatingMenuChoice("Agent default", selected: defaultMode == nil) {
            defaultMode = nil
            dismiss()
          }
        ]
          + (permissionModes?.modes ?? []).map { mode in
            FloatingMenuChoice(
              mode.name, detail: mode.detail,
              systemImage: mode.fullAccess ? "exclamationmark.shield" : "shield",
              selected: mode.id == defaultMode
            ) {
              defaultMode = mode.id
              dismiss()
            }
          }
      }
      .help("Permission mode new \(harness.name) panes start in")
      .accessibilityLabel("Default permission mode for \(harness.name)")
    }
  }

  /// A slot of its own on every row, so the columns line up whether or not the row has the menu.
  private var manageSlot: some View {
    Group {
      if let customLaunch {
        Menu {
          Button("Edit") { edit(customLaunch) }
          Button("Remove", role: .destructive) { remove(customLaunch) }
        } label: {
          Image(systemName: "ellipsis")
            .font(.system(size: MacTheme.TypeScale.label, weight: .semibold))
            .foregroundStyle(MacTheme.muted)
        }
        .menuStyle(.borderlessButton)
        .accessibilityLabel("Manage \(harness.name)")
      } else {
        Color.clear
      }
    }
    .frame(width: DesignTokens.Control.height)
  }

  private var identity: some View {
    VStack(alignment: .leading, spacing: MacTheme.Space.x2) {
      HStack(spacing: MacTheme.Space.x8) {
        Text(harness.name)
          .font(MacTheme.ui(14, weight: .semibold))
          .lineLimit(1)
        if isDefault {
          Text("default")
            .font(MacTheme.ui(MacTheme.TypeScale.micro, weight: .semibold))
            .foregroundStyle(MacTheme.secondary)
            .padding(.horizontal, MacTheme.Space.x7)
            .padding(.vertical, MacTheme.Space.x1)
            .background(MacTheme.well, in: Capsule())
        }
      }
      Text(versionLabel)
        .font(MacTheme.mono(MacTheme.TypeScale.micro, weight: .medium))
        .foregroundStyle(MacTheme.muted)
        .lineLimit(1)
    }
    .frame(width: 132, alignment: .leading)
  }

  private var status: some View {
    Button {
      showingStatus = true
    } label: {
      HStack(spacing: MacTheme.Space.x6) {
        Circle().fill(statusColor).frame(width: 7, height: 7)
        Text(HarnessPickerModel.statusLabel(for: harness))
          .font(MacTheme.ui(MacTheme.TypeScale.control, weight: .semibold))
          .foregroundStyle(MacTheme.secondary)
      }
      .frame(width: 100, alignment: .leading)
      .contentShape(Rectangle())
    }
    .buttonStyle(.plain)
    .accessibilityLabel("\(harness.name): \(HarnessPickerModel.statusLabel(for: harness))")
    .popover(isPresented: $showingStatus) {
      VStack(alignment: .leading, spacing: MacTheme.Space.x10) {
        Text(HarnessPickerModel.statusLabel(for: harness))
          .font(MacTheme.ui(MacTheme.TypeScale.caption, weight: .semibold))
        Text(HarnessPickerModel.statusReason(for: harness))
          .font(MacTheme.ui(MacTheme.TypeScale.caption))
          .fixedSize(horizontal: false, vertical: true)
        if harness.available && !isDefault {
          Button("Make default") {
            makeDefault()
            showingStatus = false
          }
          .buttonStyle(.floatingSecondary)
        }
      }
      .padding(MacTheme.Space.x16)
      .frame(width: 260, alignment: .leading)
    }
  }

  private var versionLabel: String {
    guard let version = harness.version, !version.isEmpty else {
      return "Version unavailable · ACP"
    }
    return "\(version) · ACP"
  }

  private var modelLabel: String {
    if let option = options.first(where: \.isModel),
      case .v0(let value) = option.currentValue
    {
      return option.options.first(where: { $0.value == value })?.name ?? value
    }
    return catalogue?.models.first?.name ?? "Default"
  }

  private var effortLabel: String {
    guard
      let option = options.first(where: \.isEffort), case .v0(let value) = option.currentValue
    else { return "Default" }
    return option.options.first(where: { $0.value == value })?.name ?? value.capitalized
  }

  private var options: [ConfigOption] { catalogue?.options ?? harness.options }

  private var permissionModes: AgentPermissionModes? { AgentPermissionModes(options: options) }

  private var statusColor: Color {  // `shownState`: what is found; `statusReason`: the real state
    switch HarnessPickerModel.shownState(for: harness) {
    case .ready: MacTheme.success
    case .sign_in, .check_setup, .unknown: MacTheme.warning
    case .not_checked, .not_installed: MacTheme.muted
    }
  }
}

private struct CustomHarnessEditor: View {
  private struct Fields: Equatable {
    var name: String
    var command: String
    var arguments: String
    var version: String
    var environment: String

    init(from original: HarnessLaunch?) {
      name = original?.name ?? ""
      command = original?.command ?? ""
      arguments = original?.args.joined(separator: "\n") ?? ""
      version = original?.version ?? "custom"
      environment =
        original?.environment?.map { "\($0.key)=\($0.value)" }.joined(separator: "\n") ?? ""
    }
  }

  @Bindable var client: EngineClient
  let original: HarnessLaunch?
  @Binding var isPresented: Bool
  private let initial: Fields
  @State private var fields: Fields
  @State private var submitting = false
  @State private var askingToDiscard = false
  @State private var failure: String?

  init(client: EngineClient, original: HarnessLaunch?, isPresented: Binding<Bool>) {
    self.client = client
    self.original = original
    _isPresented = isPresented
    let initial = Fields(from: original)
    self.initial = initial
    _fields = State(initialValue: initial)
  }

  var body: some View {
    let pad = MacTheme.Space.x24
    MacSheetSurface(kind: .harnessEditor) { plan in
      ScrollingSheet(
        heightLimit: plan.heightLimit, spacing: MacTheme.Space.x14,
        insets: EdgeInsets(top: pad, leading: pad, bottom: pad, trailing: pad)
      ) {
        PreferenceSheetHeader(
          title: original == nil ? "Add custom agent" : "Edit custom agent",
          summary: "Use an installed ACP-compatible command. No install command is ever run.",
          canCancel: !submitting
        ) { requestClose() }
      } fields: {
        PreferenceSheetField(
          client, "Display name · required", text: $fields.name, prompt: "My agent")
        PreferenceSheetField(
          client, "Command · required", text: $fields.command, prompt: "agent-command")
        PreferenceSheetField(
          client, "Version · required", text: $fields.version, prompt: "custom")
        PreferenceSheetField(
          client, "Arguments · one per line", text: $fields.arguments,
          prompt: "acp\n--optional-flag", lines: true)
        PreferenceSheetField(
          client, "Environment · key=value per line", text: $fields.environment,
          prompt: "OPTION=value", lines: true)
        if parsedEnvironment == nil {
          Text("Each line needs NAME=value")
            .font(MacTheme.ui(MacTheme.TypeScale.small, weight: .semibold))
            .foregroundStyle(MacTheme.danger)
        }
        Text(
          "The command inherits your login environment. PATH, HOME, USER and Soyeht profile "
            + "variables cannot be overridden."
        )
        .font(MacTheme.ui(MacTheme.TypeScale.small))
        .foregroundStyle(MacTheme.muted)
      } footer: {
        PreferenceSheetFailure(text: failure)
        HStack {
          Spacer()
          Button(original == nil ? "Add agent" : "Save changes") { save() }
            .buttonStyle(.floatingPrimary)
            .keyboardShortcut(.defaultAction)
            .disabled(!valid || submitting)
        }
      }
    }
    .background(MacTheme.face)
    .foregroundStyle(MacTheme.ink)
    .confirmsDiscardOnClose(
      "custom-harness", hasChanges: hasChanges, canClose: !submitting, asking: $askingToDiscard
    ) { isPresented = false }
  }

  private var hasChanges: Bool { fields != initial }

  private func requestClose() {
    guard !submitting else { return }
    if hasChanges { askingToDiscard = true } else { isPresented = false }
  }

  private var parsedEnvironment: [HarnessEnvironmentVariable]? {
    let lines = fields.environment.split(whereSeparator: \.isNewline)
      .map(String.init)
      .filter { !$0.trimmingCharacters(in: .whitespaces).isEmpty }
    guard !lines.isEmpty else { return [] }
    var values: [HarnessEnvironmentVariable] = []
    for line in lines {
      let pieces = line.split(separator: "=", maxSplits: 1, omittingEmptySubsequences: false)
      guard pieces.count == 2, !pieces[0].trimmingCharacters(in: .whitespaces).isEmpty else {
        return nil
      }
      values.append(HarnessEnvironmentVariable(key: String(pieces[0]), value: String(pieces[1])))
    }
    return values
  }

  private var valid: Bool {
    !fields.name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
      && !fields.command.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
      && !fields.version.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
      && parsedEnvironment != nil
  }

  private func save() {
    guard !submitting, let environment = parsedEnvironment else { return }
    submitting = true
    failure = nil
    let launch = HarnessLaunch(
      id: original?.id ?? "custom.\(UUID().uuidString.lowercased())",
      name: fields.name.trimmingCharacters(in: .whitespacesAndNewlines),
      command: fields.command.trimmingCharacters(in: .whitespacesAndNewlines),
      args: fields.arguments.split(whereSeparator: \.isNewline).map(String.init),
      version: fields.version.trimmingCharacters(in: .whitespacesAndNewlines),
      environment: environment.isEmpty ? nil : environment)
    Task {
      do {
        if original == nil {
          _ = try await client.createCustomHarness(launch)
        } else {
          _ = try await client.updateCustomHarness(launch)
        }
        isPresented = false
      } catch {
        failure = error.localizedDescription
        submitting = false
      }
    }
  }
}

private struct RawTerminalPreferenceRow: View {
  let sharesHostFiles: Bool

  var body: some View {
    HStack(spacing: MacTheme.Space.x14) {
      VStack(alignment: .leading, spacing: MacTheme.Space.x2) {
        Text("Default shell").font(MacTheme.ui(14, weight: .semibold))
        Text(
          TerminalFontSizePolicy.summary(
            fontSize: TerminalFontSizeStore.shared.size, localShell: shell,
            sharesHostFiles: sharesHostFiles)
        )
        .font(MacTheme.mono(MacTheme.TypeScale.micro, weight: .medium))
        .foregroundStyle(MacTheme.muted)
      }
      .frame(width: 200, alignment: .leading)
      PreferenceChip(
        icon: "waveform.path.ecg", text: "Detect agent state heuristically", opensMenu: false)
      Spacer()
      Text("Always on")
        .font(MacTheme.ui(MacTheme.TypeScale.control, weight: .semibold))
        .foregroundStyle(MacTheme.secondary)
    }
    .preferenceRowSurface()
  }

  private var shell: String { ProcessInfo.processInfo.environment["SHELL"] ?? "/bin/zsh" }
}
