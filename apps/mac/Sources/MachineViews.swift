import AppKit
import SoyehtClient
import SoyehtProtocol
import SwiftUI

/// What the window calls the computer it runs on.
private let thisMac = "This Mac"

/// The colour of a machine's state dot, from the palette's roles.
@MainActor private func dot(_ state: MachineStatus.State) -> Color {
  switch state {
  case .connected: MacTheme.success
  case .connecting, .notReachable: MacTheme.warning
  case .needsPerson, .changed, .sameEngine, .revoked: MacTheme.danger
  }
}

extension MachineRegistry {
  /// The name of the machine the window shows.
  var shownName: String { machineInView?.displayName ?? thisMac }
}

/// The machine this window shows, and the list to change it: this computer's own engine, then
/// each saved machine with its state (contract 22). Choosing one swaps the whole window to that
/// engine's workspaces; a machine that cannot be reached stays in the list as last known.
struct MachineSwitcher: View {
  @Bindable var machines: MachineRegistry
  let onAdd: () -> Void
  /// The width the name is cut to with an ellipsis in a narrow window (`TopBarLayoutPolicy`);
  /// nil shows the whole name.
  var nameWidth: Double?
  @State private var presented = false

  var body: some View {
    Button {
      presented.toggle()
    } label: {
      HStack(spacing: MacTheme.Space.x6) {
        Circle().fill(activeDot).frame(width: MacTheme.Space.x7, height: MacTheme.Space.x7)
        Text(activeName).lineLimit(1)
          .frame(width: nameWidth.map { CGFloat($0) }, alignment: .leading)
        Image(systemName: "chevron.down").accessibilityHidden(true)
      }
      .font(MacTheme.chrome(MacTheme.TypeScale.caption, weight: .bold))
      .foregroundStyle(MacTheme.ink)
      .padding(.horizontal, MacTheme.Space.x12)
      .fixedSize(horizontal: true, vertical: false)
      .frame(height: MacPaneLayoutMetrics.topBarControlHeight)
      .neoRaised(radius: MacTheme.Radius.pill, elevation: .pill)
    }
    .paletteFocusRing(Capsule())
    .help(nameWidth == nil ? "Machines" : activeName)
    .accessibilityLabel("Machine: \(activeName)")
    .accessibilityIdentifier("machine-switcher")
    .popover(isPresented: $presented, arrowEdge: .bottom) { list }
  }

  private var activeName: String { machines.shownName }
  private var activeDot: Color {
    machines.machineInView.map { dot($0.status.state) }
      ?? (machines.local.connected && !machines.loadFailed ? MacTheme.success : MacTheme.warning)
  }

  private var list: some View {
    VStack(alignment: .leading, spacing: MacTheme.Space.x4) {
      row(
        name: thisMac, detail: nil,
        color: machines.local.connected ? MacTheme.success : MacTheme.warning,
        selected: machines.selection == .local, id: "local"
      ) { choose(.local) }
      if machines.loadFailed {
        Text(ClientPolicy.machineListUnreadable)
          .font(MacTheme.chrome(MacTheme.TypeScale.small))
          .foregroundStyle(MacTheme.warning).multilineTextAlignment(.leading)
          .padding(.horizontal, MacTheme.Space.x10)
          .accessibilityIdentifier("machine-list-unreadable")
      }
      ForEach(machines.handles) { handle in
        let status = handle.status
        row(
          name: handle.displayName,
          detail: machines.switcherDetail(for: handle, localName: thisMac),
          color: dot(status.state), selected: machines.selection == .machine(handle.id),
          id: handle.id
        ) { choose(.machine(handle.id)) }
      }
      Divider()
      Button {
        presented = false
        onAdd()
      } label: {
        Label("Add machine…", systemImage: "plus")
          .font(MacTheme.chrome(MacTheme.TypeScale.caption, weight: .semibold))
          .foregroundStyle(MacTheme.accent)
          .padding(.horizontal, MacTheme.Space.x10).padding(.vertical, MacTheme.Space.x6)
      }
      .accessibilityIdentifier("machine-add")
    }
    .padding(MacTheme.Space.x10)
    .frame(minWidth: DesignTokens.Layout.machineListMinWidth)
    .background(MacTheme.canvas).foregroundStyle(MacTheme.ink)
    .ignoresStrayKeys()
  }

  private func row(
    name: String, detail: String?, color: Color, selected: Bool, id: String,
    action: @escaping () -> Void
  ) -> some View {
    Button(action: action) {
      HStack(alignment: .firstTextBaseline, spacing: MacTheme.Space.x8) {
        Circle().fill(color).frame(width: MacTheme.Space.x7, height: MacTheme.Space.x7)
        VStack(alignment: .leading, spacing: MacTheme.Space.x2) {
          Text(name).font(MacTheme.chrome(MacTheme.TypeScale.control, weight: .semibold))
          if let detail {
            Text(detail).font(MacTheme.chrome(MacTheme.TypeScale.small))
              .foregroundStyle(MacTheme.secondary).lineLimit(2).multilineTextAlignment(.leading)
          }
        }
        Spacer(minLength: MacTheme.Space.x8)
        if selected { Image(systemName: "checkmark").foregroundStyle(MacTheme.accent) }
      }
      .padding(.horizontal, MacTheme.Space.x10).padding(.vertical, MacTheme.Space.x6)
      .contentShape(Rectangle())
    }
    .accessibilityIdentifier("machine-row-\(id)")
  }

  private func choose(_ selection: MachineSelection) {
    machines.select(selection)
    presented = false
  }
}

/// The strip of the machine in view, when there is something to say about it: it is not
/// connected, or the machine would stop its engine when the person logs out.
struct MachineStripOverlay: View {
  let machines: MachineRegistry
  /// Kept here so the confirmation sheet stays up if the machine connects while asked.
  @State private var removal: (handle: MachineHandle, kind: MachineRemoval)?

  var body: some View {
    ZStack {
      if let handle = machines.machineInView,
        handle.status.state != .connected || handle.lingerWarning != nil
      {
        MachineStrip(machines: machines, handle: handle) { askRemoval(of: handle) }
          .frame(maxWidth: DesignTokens.Layout.machineStripMaxWidth)
          .coversPanes("machine-strip")
          .padding(.top, DesignTokens.Layout.topBarHeight + MacTheme.Space.x16)
      }
    }
    .zIndex(20)
    .questionSheet(removal.map(question)) { answer in
      if answer == .confirm, let removal {
        remove(
          removal.handle.id, name: removal.handle.displayName,
          leavingMoveOpen: removal.kind == .asksAboutTheMove)
      }
      removal = nil
    }
  }

  /// The question is not asked about a machine that would not be removed.
  private func askRemoval(of handle: MachineHandle) {
    guard !machines.removing.contains(handle.id) else { return }
    let kind = machines.removal(of: handle.id)
    if kind == .refuses {
      machines.active.problem = MachineError.moveOpen.localizedDescription
    } else {
      removal = (handle, kind)
    }
  }

  /// The removal's question, with what would be lost of what was typed here.
  private func question(
    _ removal: (handle: MachineHandle, kind: MachineRemoval)
  ) -> QuestionPresentation {
    let notes: [String?] = [
      removal.kind.note,
      removal.handle.client.unsentEditsNote(ClientPolicy.machineRemoveUnsentLoss),
    ]
    return .removingMachine(
      removal.handle.displayName,
      notes: notes.compactMap { $0 } + removal.handle.removalNotes,
      about: removal.handle.id)
  }

  private func remove(_ id: String, name: String, leavingMoveOpen: Bool) {
    Task { @MainActor in
      do {
        let result = try await machines.remove(id, leavingMoveOpen: leavingMoveOpen)
        // The window shows the engine in view: this machine's, if it could not be removed.
        if let text = result.text { machines.active.problem = "\(name): \(text)" }
      } catch { machines.active.problem = error.localizedDescription }
    }
  }
}

/// Over the workspaces of a saved machine: which machine this is, its state in words, and what the
/// person can do about it. Every question about a machine names it (contract 22, section 7).
struct MachineStrip: View {
  @Bindable var machines: MachineRegistry
  let handle: MachineHandle
  let onRemove: () -> Void
  /// The question before a changed engine is accepted, while it is on screen.
  @State private var changeAsked: QuestionPresentation?

  var body: some View {
    let status = handle.status
    VStack(alignment: .leading, spacing: MacTheme.Space.x8) {
      HStack(spacing: MacTheme.Space.x10) {
        Circle().fill(dot(status.state)).frame(width: MacTheme.Space.x7, height: MacTheme.Space.x7)
        Text(handle.displayName)
          .font(MacTheme.chrome(MacTheme.TypeScale.control, weight: .bold))
        Text(status.state == .connected ? "connected" : status.text)
          .font(MacTheme.chrome(MacTheme.TypeScale.caption)).foregroundStyle(MacTheme.secondary)
          .lineLimit(3).textSelection(.enabled)
          .accessibilityIdentifier("machine-status")
        Spacer(minLength: MacTheme.Space.x8)
        actions(status)
      }
      if let command = status.command { commandLine(command) }
      if let warning = handle.lingerWarning {
        Text(warning.text).font(MacTheme.chrome(MacTheme.TypeScale.caption))
          .foregroundStyle(MacTheme.warning).accessibilityIdentifier("machine-linger")
        HStack {
          commandLine(warning.command)
          Button("Check again") { handle.client.recheckLogoutBehaviour() }
            .buttonStyle(.paneSecondary).accessibilityIdentifier("machine-linger-recheck")
          Button("Dismiss") { handle.dismissLingerWarning() }
            .buttonStyle(.paneSecondary).accessibilityIdentifier("machine-linger-dismiss")
        }
      }
    }
    .padding(MacTheme.Space.x12)
    .neoRaised(radius: MacTheme.Radius.card, elevation: .panel)
    .accessibilityElement(children: .contain)
    .accessibilityIdentifier("machine-strip")
  }

  @ViewBuilder private func actions(_ status: MachineStatus) -> some View {
    HStack(spacing: MacTheme.Space.x8) {
      if let title = status.confirmTitle {
        Button(title) { askConfirmation() }.buttonStyle(.panePrimary)
          .accessibilityIdentifier("machine-confirm")
      }
      if status.canTryAgain {
        Button(status.retryTitle) { handle.tryAgain() }.buttonStyle(.panePrimary)
          .disabled(status.isDialling)
          .accessibilityIdentifier("machine-try-again")
      } else if status.state == .notReachable {
        Button(status.retryTitle) { handle.tryAgain() }.buttonStyle(.paneSecondary)
          .disabled(status.isDialling)
          .accessibilityIdentifier("machine-try-again")
      }
      let removing = machines.removing.contains(handle.id)
      Button(removing ? "Removing…" : "Remove", action: onRemove).buttonStyle(.paneSecondary)
        .disabled(removing)
        .accessibilityIdentifier("machine-remove")
    }
    .questionSheet(changeAsked) { answer in
      if answer == .confirm { confirm() }
      changeAsked = nil
    }
  }

  private func commandLine(_ command: String) -> some View {
    HStack(spacing: MacTheme.Space.x8) {
      Text(verbatim: command).font(MacTheme.mono(MacTheme.TypeScale.caption))
        .textSelection(.enabled).lineLimit(2)
        .accessibilityIdentifier("machine-command")
      Button("Copy") {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(command, forType: .string)
      }
      .buttonStyle(.paneSecondary)
    }
  }

  /// Asked only while going on with another engine would lose something typed here.
  private var changeQuestion: QuestionPresentation? {
    guard let title = handle.status.confirmTitle,
      let note = handle.client.unsentEditsNote(ClientPolicy.machineChangeUnsentLoss)
    else { return nil }
    return .changingEngine(title, note: note, about: handle.id)
  }

  private func askConfirmation() {
    let question = changeQuestion
    changeAsked = question
    if question == nil { confirm() }
  }

  private func confirm() {
    do { try machines.confirmChange(of: handle.id) } catch {
      handle.client.problem = error.localizedDescription
    }
  }
}

/// The pane area of a machine that is not connected: whose it is, and the way back to this
/// computer. Its state, "Try again" and "Remove" are in the strip above (`MachineStrip`), and
/// nothing here is about this computer's own engine (`EngineInView`).
struct MachineAwayStage: View {
  let machines: MachineRegistry
  let name: String

  var body: some View {
    VStack(spacing: MacTheme.Space.x18) {
      SoyehtMark()
      Text(name).font(MacTheme.chrome(MacTheme.TypeScale.heading, weight: .bold))
        .lineLimit(1).truncationMode(.middle)
      Text(ClientPolicy.machineAway)
        .font(MacTheme.chrome(MacTheme.TypeScale.control)).foregroundStyle(MacTheme.secondary)
        .multilineTextAlignment(.center)
      Button("Show \(thisMac)") { machines.select(.local) }.buttonStyle(NeoPillButtonStyle())
        .accessibilityIdentifier("machine-show-local")
    }
    .frame(maxWidth: DesignTokens.Layout.readinessWidth)
    .accessibilityElement(children: .contain)
    .accessibilityIdentifier("machine-away")
  }
}

/// How a machine is added: the text of an `ssh` target, or the link another computer shows when it
/// opens its pairing window (contract 22, sections 4 and 5).
struct AddMachineSheet: View {
  private enum Way: String, CaseIterable, Identifiable {
    case ssh = "SSH"
    case paired = "Paired"
    var id: String { rawValue }
  }

  @Bindable var machines: MachineRegistry
  let close: () -> Void
  @State private var way = Way.ssh
  @State private var target = ""
  @State private var link = ""
  @State private var name = ""
  @State private var failure: String?
  @State private var pairing: PairingSession?
  @State private var task: Task<Void, Never>?
  @FocusState private var focused: Bool

  private var valid: Bool {
    way == .ssh
      ? SSHTarget(parsing: target) != nil : !link.trimmingCharacters(in: .whitespaces).isEmpty
  }

  var body: some View {
    VStack(alignment: .leading, spacing: MacTheme.Space.x14) {
      Text("Add machine").font(MacTheme.chrome(MacTheme.TypeScale.heading, weight: .bold))
      FloatingSegments("Connection", choices: Way.allCases, selection: $way, title: \.rawValue)
        .disabled(pairing != nil)
        .accessibilityIdentifier("machine-way")
      explanation
      if way == .ssh {
        field("user@host or a Host of your SSH configuration", text: $target, id: "machine-target")
          .focused($focused)
      } else {
        field("The link the other computer shows", text: $link, id: "machine-link")
          .focused($focused).disabled(pairing != nil)
      }
      field("Name (optional)", text: $name, id: "machine-name").disabled(pairing != nil)
      if way == .ssh && !target.isEmpty && !valid {
        Text("That is not a host the SSH route can use. Write user@host, host:port or a name.")
          .font(MacTheme.chrome(MacTheme.TypeScale.caption)).foregroundStyle(MacTheme.danger)
          .accessibilityIdentifier("machine-target-invalid")
      }
      if let pairing, !pairing.fingerprint.isEmpty { comparison(pairing) }
      if let failure {
        Text(failure).font(MacTheme.chrome(MacTheme.TypeScale.caption))
          .foregroundStyle(MacTheme.danger).accessibilityIdentifier("machine-failure")
      }
      HStack {
        Spacer()
        Button("Cancel", action: cancel).buttonStyle(.paneSecondary)
          .accessibilityIdentifier("machine-cancel")
        Button("Add", action: add).buttonStyle(.panePrimary).disabled(!valid || pairing != nil)
          .keyboardShortcut(.defaultAction).accessibilityIdentifier("machine-save")
      }
    }
    .padding(MacTheme.Space.x18)
    .closesOnEscape(cancel)
    .macSheetSurface(.addMachine).background(MacTheme.canvas).foregroundStyle(MacTheme.ink)
    .onChange(of: way) { failure = nil }
    .onChange(of: target) { failure = nil }
    .onChange(of: link) { failure = nil }
    .onAppear { focused = true }
  }

  private var explanation: some View {
    Text(
      way == .ssh
        ? "A computer you sign in to with SSH. Soyeht runs there and keeps its terminals and agents going when this window closes."
        : "Open the pairing window on the other computer, paste its link here, compare the code and allow this computer there. It will be able to do everything you can do at that computer."
    )
    .font(MacTheme.chrome(MacTheme.TypeScale.caption)).foregroundStyle(MacTheme.secondary)
  }

  /// The code the other computer shows: the person compares and allows it there. A Linux computer
  /// also asks for the digits only this one was given (ADR 0164).
  private func comparison(_ session: PairingSession) -> some View {
    VStack(alignment: .leading, spacing: MacTheme.Space.x6) {
      if let code = session.approvalCode {
        Text(ClientPolicy.pairingCodeTitle).font(
          MacTheme.chrome(MacTheme.TypeScale.body, weight: .semibold))
        Text(code).font(MacTheme.mono(MacTheme.TypeScale.heading, weight: .semibold))
          .textSelection(.enabled).accessibilityIdentifier("machine-approval-code")
        Text(ClientPolicy.pairingCodeInstruction).font(MacTheme.chrome(MacTheme.TypeScale.caption))
          .foregroundStyle(MacTheme.secondary)
      }
      // Smaller beside the digits, so that nobody types this one.
      Text(session.comparisonCode).font(
        session.approvalCode == nil
          ? MacTheme.mono(MacTheme.TypeScale.heading, weight: .semibold)
          : MacTheme.mono(MacTheme.TypeScale.caption)
      )
      .accessibilityIdentifier("machine-comparison-code")
      Group {
        if session.approvalCode != nil { Text(ClientPolicy.pairingCodeMismatch) }
        Text(session.status)
      }
      .font(MacTheme.chrome(MacTheme.TypeScale.caption)).foregroundStyle(MacTheme.secondary)
    }
  }

  private func field(_ prompt: String, text: Binding<String>, id: String) -> some View {
    TextField(prompt, text: text)
      .textFieldStyle(.plain)
      .font(MacTheme.ui(MacTheme.TypeScale.body))
      .padding(MacTheme.Space.x10)
      .background(MacTheme.well, in: RoundedRectangle(cornerRadius: MacTheme.Radius.control))
      .autocorrectionDisabled()
      .accessibilityIdentifier(id)
  }

  private func cancel() {
    task?.cancel()
    pairing?.cancel()
    close()
  }

  private func add() {
    failure = nil
    let label = name.trimmingCharacters(in: .whitespaces)
    if way == .paired { return pair(label) }
    do {
      let handle = try machines.add(name: label, target: target)
      machines.select(.machine(handle.id))
      close()
    } catch {
      failure = error.localizedDescription
    }
  }

  private func pair(_ label: String) {
    let session = PairingSession()
    pairing = session
    task = Task { @MainActor in
      defer { pairing = nil }
      do {
        // The system's name for this computer may ask the network: not on the main actor.
        let deviceName = await Task.detached { Host.current().localizedName ?? "Mac" }.value
        try Task.checkCancellation()
        let handle = try await machines.addPaired(
          name: label, link: link, session: session, deviceName: deviceName)
        machines.select(.machine(handle.id))
        close()
      } catch is CancellationError {
        // The person cancelled: nothing to say.
      } catch {
        failure = error.localizedDescription
      }
    }
  }
}

/// The window of the engine the person chose. Another engine is another window's worth of state:
/// it is built again, so nothing of one engine's views is carried to another's.
struct MachineWindow: View {
  let machines: MachineRegistry
  let webHost: MacWebHost

  var body: some View {
    WorkspaceWindow(client: machines.active, machines: machines, webHost: webHost)
      .id(ObjectIdentifier(machines.active))
  }
}
