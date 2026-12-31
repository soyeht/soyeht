import SoyehtClient
import SoyehtProtocol
import SwiftUI

struct NewTaskSheet: View {
  @Bindable var client: EngineClient
  let workspaceId: String
  let close: () -> Void
  @State private var title = ""
  @State private var description = ""
  @State private var mustNotChange = ""
  @State private var howToVerify = ""
  @State private var priority = TaskPriority.medium
  @State private var createWorktree = true
  @State private var permissionMode: String?
  @State private var workspaceDefault = true
  @State private var harness = ""
  @State private var model = ""
  @State private var effort = ""
  @State private var dependencies: Set<String> = []
  @State private var showHowToVerify = false
  @State private var submitting = false
  @State private var failure: String?
  @State private var shown = Shown()

  private var valid: Bool {
    missingRequiredFields.isEmpty && (workspaceDefault || !harness.isEmpty)
  }
  private var missingRequiredFields: [String] {
    TaskPresentation.missingRequiredFields(
      title: title, description: description, mustNotChange: mustNotChange)
  }
  private var actionHint: String {
    TaskPresentation.actionHint(
      missing: missingRequiredFields, workspaceDefault: workspaceDefault, harness: harness,
      shortcuts: "⌘↩ create · ⇧⌘↩ create & dispatch")
  }
  private var catalogue: AgentCatalogue? { client.agentCatalogues[harness] }
  private var permissionModes: AgentPermissionModes? {
    catalogue.flatMap { AgentPermissionModes(options: $0.options) }
  }
  private var preferredMode: String? {
    workspaceDefault ? nil : client.defaultPermissionMode(harness: harness)
  }
  private var effortOption: ConfigOption? {
    catalogue?.options.first(where: \.isEffort)
  }

  var body: some View {
    MacSheetSurface(kind: .newTask) { plan in
      ScrollingSheet(
        heightLimit: plan.heightLimit, spacing: MacTheme.Space.x14,
        insets: EdgeInsets(top: 18, leading: 22, bottom: 18, trailing: 22)
      ) {
        header
      } fields: {
        fields
      } footer: {
        if let failure {
          Text(failure).font(MacTheme.ui(MacTheme.TypeScale.small, weight: .semibold))
            .foregroundStyle(MacTheme.danger)
        }
        actions
      }
    }
    .background(MacTheme.face).foregroundStyle(MacTheme.ink)
    .closesOnEscape(close)
    .onDisappear { shown.isOpen = false }
    .onAppear { client.refreshHarnesses() }
    .onChange(of: harness) { _, value in
      model = ""
      effort = ""
      permissionMode = nil
      if !value.isEmpty { client.refreshCatalogue(harness: value) }
    }
  }

  private var header: some View {
    HStack(alignment: .top, spacing: MacTheme.Space.x8) {
      VStack(alignment: .leading, spacing: 3) {
        Text("New task").font(MacTheme.ui(MacTheme.TypeScale.body, weight: .semibold))
        Text("It enters this workspace list. An agent can claim it, or you can dispatch it.")
          .font(MacTheme.ui(MacTheme.TypeScale.caption)).foregroundStyle(MacTheme.secondary)
      }
      Spacer()
      TaskSheetCloseButton(action: close)
    }
  }

  @ViewBuilder private var fields: some View {
    TaskField(client: client, title: "Title · required", text: $title)
    TaskEditor(
      client: client, title: "Description · required", text: $description,
      accessoryAction: { showHowToVerify = true }
    )
    .popover(isPresented: $showHowToVerify, arrowEdge: .bottom) { verificationEditor }
    TaskEditor(client: client, title: "Must not change · required", text: $mustNotChange)
    runnerOptions
    // A Mac set to show its scroll bars always would cut a gutter into the form.
    taskOptions.forceEnclosingOverlayScrollers()
  }

  private var runnerOptions: some View {
    VStack(alignment: .leading, spacing: MacTheme.Space.x14) {
      DialogFieldLabel(title: "Who will run")
      HStack(spacing: MacTheme.Space.x10) {
        runnerMenu
        Spacer()
        WorkspaceDefaultToggle(isOn: $workspaceDefault).fixedSize()
      }.padding(EdgeInsets(top: 10, leading: 12, bottom: 10, trailing: 12))
    }
  }

  /// The four choices share a line while they fit whole, else two lines of two; a label is cut
  /// only when even that does not hold it, and a control never is.
  private var taskOptions: some View {
    ViewThatFits(in: .horizontal) {
      HStack(spacing: MacTheme.Space.x8) {
        priorityMenu
        worktreeMenu
        permissionMenu
        dependencyMenu
      }
      VStack(alignment: .leading, spacing: MacTheme.Space.x8) {
        HStack(spacing: MacTheme.Space.x8) {
          priorityMenu
          worktreeMenu
        }
        HStack(spacing: MacTheme.Space.x8) {
          permissionMenu
          dependencyMenu
        }
      }
    }
    .menuIndicator(.hidden).buttonStyle(.plain).fixedSize(horizontal: false, vertical: true)
  }

  private var priorityMenu: some View {
    Menu {
      ForEach(TaskPriority.all, id: \.rawValue) { value in
        Button(value.title) { priority = value }
      }
    } label: {
      DialogOptionLabel(title: priority.title.lowercased(), icon: "flag")
    }
  }

  private var worktreeMenu: some View {
    Menu {
      Button(createWorktree ? "Use the workspace directly" : "Create a task worktree") {
        createWorktree.toggle()
      }
    } label: {
      DialogOptionLabel(
        title: createWorktree ? "worktree" : "workspace", icon: "arrow.triangle.branch")
    }
  }

  private var permissionMenu: some View {
    Menu {
      PermissionModeChoices(
        modes: permissionModes, selection: $permissionMode, preferred: preferredMode)
    } label: {
      DialogOptionLabel(
        title: PermissionModeChoices.title(
          modes: permissionModes, selection: permissionMode,
          preferred: preferredMode
        ).lowercased(),
        icon: "checkmark.shield")
    }
    .disabled(workspaceDefault)
  }

  private var dependencyMenu: some View {
    Menu {
      ForEach(client.tasks(in: workspaceId), id: \.taskId) { task in
        Button {
          toggleDependency(task.taskId)
        } label: {
          Label(
            "\(task.taskId) · \(task.title)",
            systemImage: dependencies.contains(task.taskId) ? "checkmark" : "circle")
        }
      }
    } label: {
      DialogOptionLabel(title: dependencyTitle, icon: "link")
    }
  }

  private var runnerMenu: some View {
    Menu {
      Button("Workspace default") { workspaceDefault = true }
      Section("Agent") {
        ForEach(client.harnesses.filter(\.available), id: \.id) { value in
          Button(value.name) {
            workspaceDefault = false
            harness = value.id
          }
        }
      }
      if !workspaceDefault, !harness.isEmpty {
        Section("Model") {
          Button("Agent default") { model = "" }
          ForEach(catalogue?.models ?? [], id: \.id) { value in
            Button(value.name) { model = value.id }
          }
        }
        Section("Effort") {
          Button("Agent default") { effort = "" }
          ForEach(effortOption?.options ?? [], id: \.value) { value in
            Button(value.name) { effort = value.value }
          }
        }
      }
    } label: {
      HStack(spacing: MacTheme.Space.x6) {
        Image(systemName: "cpu").font(.system(size: MacTheme.TypeScale.label, weight: .medium))
        Text(runnerTitle).font(MacTheme.ui(MacTheme.TypeScale.caption, weight: .semibold))
          .lineLimit(1)
        Image(systemName: "chevron.down").font(
          .system(size: MacTheme.TypeScale.control, weight: .medium)
        )
        .foregroundStyle(MacTheme.muted)
      }
      .foregroundStyle(MacTheme.ink)
      .floatingField()
    }.menuIndicator(.hidden).buttonStyle(.plain)
  }

  private var runnerTitle: String {
    TaskPresentation.runnerTitle(
      workspaceDefault: workspaceDefault,
      harnessName: client.harnesses.first { $0.id == harness }?.name,
      modelName: catalogue?.models.first { $0.id == model }?.name,
      effortName: effortOption?.options.first { $0.value == effort }?.name)
  }

  private var dependencyTitle: String {
    TaskPresentation.dependencyTitle(dependencies)
  }

  private var verificationEditor: some View {
    VStack(alignment: .leading, spacing: MacTheme.Space.x12) {
      Text("How to verify · optional").font(
        MacTheme.ui(MacTheme.TypeScale.small, weight: .semibold)
      ).foregroundStyle(MacTheme.secondary)
      TextEditor(text: $howToVerify).font(MacTheme.ui(MacTheme.TypeScale.caption))
        .scrollContentBackground(.hidden).floatingField(textArea: true).frame(height: 112)
        .keepsHostPathsOut(of: $howToVerify, for: client)
        .accessibilityLabel("How to verify · optional")
    }.padding(MacTheme.Space.x18).frame(width: 360).background(MacTheme.face)
  }

  private var actions: some View {
    HStack(spacing: MacTheme.Space.x10) {
      Text(actionHint)
        .font(MacTheme.ui(MacTheme.TypeScale.control, weight: .medium))
        .foregroundStyle(valid ? MacTheme.muted : MacTheme.warning)
      Spacer()
      Button("Create in list") { create(dispatch: false) }
        .buttonStyle(.floatingSecondary).disabled(!valid || submitting)
        .accessibilityHint(valid ? "Create this task" : actionHint)
        .keyboardShortcut(.return, modifiers: [.command])
        .fixedSize()
      Button {
        create(dispatch: true)
      } label: {
        Label("Create and dispatch", systemImage: "paperplane")
      }
      .buttonStyle(.floatingPrimary).disabled(!valid || submitting)
      .accessibilityHint(valid ? "Create and dispatch this task" : actionHint)
      .keyboardShortcut(.return, modifiers: [.command, .shift])
      .fixedSize()
    }.padding(.top, MacTheme.Space.x6)
  }

  /// Whether the form is still on the screen, for an answer that arrives after it was closed.
  private final class Shown {
    var isOpen = true
  }

  private func toggleDependency(_ taskId: String) {
    if dependencies.contains(taskId) {
      dependencies.remove(taskId)
    } else {
      dependencies.insert(taskId)
    }
  }

  private func create(dispatch: Bool) {
    guard valid, !submitting else { return }
    submitting = true
    failure = nil
    let executor = TaskExecutor(
      workspaceDefault: workspaceDefault,
      harness: workspaceDefault ? nil : harness,
      model: workspaceDefault ? nil : model.nilIfEmpty,
      effort: workspaceDefault ? nil : effort.nilIfEmpty,
      permissionMode: workspaceDefault ? nil : permissionMode)
    Task { @MainActor in
      do {
        _ = try await client.createTask(
          workspaceId: workspaceId, title: title, description: description,
          howToVerify: howToVerify.nilIfEmpty, mustNotChange: mustNotChange,
          executor: executor, priority: priority, createWorktree: createWorktree,
          dependencies: dependencies.sorted(), dispatch: dispatch)
        // The answer to a closed form must not close the one opened after it.
        if shown.isOpen { close() }
      } catch {
        submitting = false
        // The window's own alert would wait behind this sheet.
        if shown.isOpen {
          failure = error.localizedDescription
        } else {
          client.problem = error.localizedDescription
        }
      }
    }
  }
}

extension String {
  fileprivate var nilIfEmpty: String? {
    let value = trimmingCharacters(in: .whitespacesAndNewlines)
    return value.isEmpty ? nil : value
  }
}
