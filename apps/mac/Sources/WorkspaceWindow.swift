import AppKit
import CoreImage.CIFilterBuiltins
import Observation
import SoyehtClient
import SoyehtProtocol
import SwiftUI

struct WorkspaceWindow: View {
  @Environment(AgentAttentionNotifications.self) private var attentionNotifications
  @Environment(WebLinkPreferences.self) private var webLinkPreferences
  @Environment(CrashNotice.self) private var crashNotice
  @Bindable var client: EngineClient
  let machines: MachineRegistry
  let webHost: MacWebHost
  @State private var addingMachine = false
  @State private var navigation = WorkspaceNavigation()
  @State private var zoom = PaneZoom()
  @State private var paneToClose: String?
  @State private var workspaceToClose: String?
  @State private var newPaneDraft: NewPaneDraft?
  @State private var showPairing = false
  @State private var deviceToRevoke: String?
  @State private var taskWorkspaceId: String?
  @State private var showPreferences = false
  @State private var selectedUsageProvider: UsageProvider?
  @State private var editorPaletteMode: EditorPaletteMode?
  @State private var slideShow = MacWritingSlideShowCoordinator()
  var body: some View {
    GeometryReader { geometry in
      workspaceChrome(windowSize: geometry.size)
        .environment(
          \.macSheetAvailableSize,
          PaneLayoutSize(width: geometry.size.width, height: geometry.size.height))
    }
    .background(MacTheme.window).foregroundStyle(MacTheme.ink).buttonStyle(.plain)
    .environment(
      \.terminalKeyboardInputEnabled, editorPaletteMode == nil && !slideShow.isPresenting
    )
    .environment(\.askToClosePane, askToClosePane)
    .sheet(isPresented: $showPairing, onDismiss: { client.clearPairCode() }) { pairing }
    .sheet(isPresented: $addingMachine) {
      AddMachineSheet(machines: machines, close: { addingMachine = false })
    }
    .projectTrustSheet(client: client, selectedWorkspaceId: selectedTaskWorkspaceId)
    .avatarSettingsSheet(client: client, selectedWorkspaceId: selectedTaskWorkspaceId)
    .modifier(
      CloseAlerts(
        paneToClose: $paneToClose, workspaceToClose: $workspaceToClose,
        paneQuestion: paneCloseQuestion, workspaceQuestion: workspaceCloseQuestion,
        closePane: closePane, closeWorkspace: closeWorkspace)
    )
    .alert(
      "Could not complete",
      isPresented: Binding(
        get: { client.problem != nil }, set: { if !$0 { client.problem = nil } })
    ) {
      Button("OK") { client.problem = nil }
    } message: {
      Text(client.problem ?? "")
    }
    .overlay(alignment: .top) { MachineStripOverlay(machines: machines) }
    .overlay(alignment: .top) {
      if let workspaceId = selectedTaskWorkspaceId,
        let missing = client.missingWorkspaceFolder(in: workspaceId)
      {
        MissingWorkspaceFolderBanner(state: missing) { askToCloseWorkspace(workspaceId) }
          .padding(.top, DesignTokens.Layout.topBarHeight + MacTheme.Space.x16)
      }
    }
    .overlay(alignment: .bottomTrailing) {
      if crashNotice.isShowing {
        CrashNoticeView().padding(MacTheme.Space.x18)
      }
    }
    .overlay(alignment: .bottom) {
      // The pairing sheet shows the same approval itself while it is open.
      if let request = client.pairRequests.first, !showPairing {
        PairApprovalView(request: request) { client.decidePairing(request, approve: $0) }
          .padding(MacTheme.Space.x20).frame(width: 420)
          .neoRaised(radius: MacTheme.Radius.card, elevation: .panel)
          .padding(.bottom, 40)
      }
    }
    .overlay {
      if showPreferences {
        ZStack {
          Color.clear.contentShape(Rectangle()).onTapGesture { showPreferences = false }
          PreferencesPanel(client: client, initialUsageProvider: selectedUsageProvider)
            .onTapGesture {}
            .transition(.scale(scale: 0.98).combined(with: .opacity))
        }
        .zIndex(40)
      }
    }
    .overlay {
      if editorPaletteMode != nil {
        ZStack {
          MacTheme.ink.opacity(0.12).contentShape(Rectangle())
            .onTapGesture { editorPaletteMode = nil }
          EditorNavigationPalette(
            client: client, workspaceId: selectedTaskWorkspaceId, mode: $editorPaletteMode
          )
        }
        .zIndex(60)
      }
    }
    .background(
      EditorDoubleShiftMonitor {
        editorPaletteMode = .everywhere
      }
    )
    .environment(
      \.filePathOpenAction,
      FilePathOpenAction { workspaceId, reference in
        openFileReference(workspaceId: workspaceId, reference: reference)
      }
    )
    .environment(
      \.webLinkOpenAction,
      WebLinkOpenAction { workspaceId, url in
        openWebLink(workspaceId: workspaceId, url: url)
      }
    )
    .onReceive(NotificationCenter.default.publisher(for: .showSoyehtPreferences)) { _ in
      selectedUsageProvider = nil
      showPreferences = true
    }
    .onReceive(NotificationCenter.default.publisher(for: .toggleSoyehtAppBar)) { _ in
      navigation.toggleAppBar()
    }
    .onReceive(NotificationCenter.default.publisher(for: .selectSoyehtWorkspaceView)) { note in
      if let destination = note.object as? WorkspaceDestination {
        selectDestination(destination)
      }
    }
    .onReceive(NotificationCenter.default.publisher(for: .showSoyehtEditorPalette)) { note in
      editorPaletteMode = note.object as? EditorPaletteMode ?? .commands
    }
    .onAppear {
      reconcileWebSessions()
      observeAttention()
      openPendingAgentAttention()
    }
    .onChange(of: webPaneKeys) { _, _ in reconcileWebSessions() }
    // The web host is this computer's: it follows the local engine, whichever engine is in view.
    .onChange(of: machines.local.connectionRevision) { _, _ in webHost.resynchronize() }
    .onChange(of: machines.local.agentAttentionRequests) { _, _ in observeAttention() }
    .onChange(of: machines.local.connected) { _, _ in observeAttention() }
    .onChange(of: client.connected) { _, _ in openPendingAgentAttention() }
    .onChange(of: attentionNotifications.pendingRoute) { _, _ in openPendingAgentAttention() }
    .onExitCommand {
      // Escape closes Preferences, else ends the zoom; a terminal and a text field that take
      // Escape never let it reach here.
      if showPreferences { showPreferences = false } else { zoom.escape(keyboardOwnsIt: false) }
    }
    .modifier(NeedsYouHost(client: client, onOpen: openNeedsYouRow))
    .modifier(WritingSlideShowHostModifier(client: client, coordinator: slideShow))
  }

  private func workspaceChrome(windowSize: CGSize) -> some View {
    let policy = MacPaneLayoutMetrics.window
    let paneViewport = policy.paneViewport(
      window: PaneLayoutSize(width: windowSize.width, height: windowSize.height),
      railOpen: navigation.appBarOpen)
    let horizontalInset = policy.horizontalInset(windowWidth: windowSize.width)
    let rowWidth = max(0, windowSize.width - 2 * horizontalInset)
    let placement = policy.horizontalPlacement(
      windowWidth: windowSize.width, railOpen: navigation.appBarOpen)

    let clearance =
      navigation.destination.drawsUnderOverlaidRail
      ? 0 : policy.railClearance(windowWidth: windowSize.width, railOpen: navigation.appBarOpen)
    let contentSize = CGSize(
      width: max(0, paneViewport.width - clearance), height: paneViewport.height)

    return VStack(spacing: CGFloat(policy.paneVerticalInset)) {
      WorkspaceTopBar(
        client: client, machines: machines, workspaceId: selectedTaskWorkspaceId,
        onAddMachine: { addingMachine = true }, onSelectWorkspace: selectWorkspace,
        onCloseWorkspace: askToCloseWorkspace,
        onNewPane: presentNewPane,
        onTasks: showTasks, onToggleAppBar: { navigation.toggleAppBar() },
        leadingSpace: policy.topBarLeading(
          windowWidth: windowSize.width,
          leadingInset: Double(DesignTokens.Layout.topBarLeadingInset)))
      ZStack(alignment: .leading) {
        workspaceContent(viewportSize: contentSize)
          .frame(width: contentSize.width, height: contentSize.height)
          .offset(x: placement.paneLeading - horizontalInset + clearance)
        if navigation.appBarOpen {
          appRail
            .frame(width: MacPaneLayoutMetrics.railWidth, height: paneViewport.height)
            .background(placement.railOverlays ? MacTheme.window : Color.clear)  // halo shows
            .offset(x: placement.railLeading - horizontalInset)
            .transition(.move(edge: .leading).combined(with: .opacity))
            .zIndex(30)
        }
      }
      .frame(width: rowWidth, height: paneViewport.height, alignment: .leading)
    }
    .padding(.top, CGFloat(policy.topInset))
    .padding(.bottom, CGFloat(policy.paneVerticalInset))
    .padding(.horizontal, CGFloat(horizontalInset))
    .frame(width: windowSize.width, height: windowSize.height)
    .focusedSceneValue(\.paneKeysActive, navigation.destination == .agents && !sheetShown)
    .modifier(
      PaneKeysHost(
        zoom: $zoom, client: client, workspaceId: selectedTaskWorkspaceId, viewport: contentSize,
        agentsPlace: navigation.destination == .agents, sheetShown: sheetShown)
    )
    .onReceive(NotificationCenter.default.publisher(for: .splitSoyehtPane)) { note in
      guard navigation.destination == .agents, let axis = note.object as? PaneSplitAxis,
        let paneId = client.selectedPaneId
      else { return }
      presentSplit(paneId, axis)
    }
    .onReceive(NotificationCenter.default.publisher(for: .newSoyehtPane)) { _ in
      guard navigation.destination == .agents else { return }
      presentNewPane()
    }
    .onReceive(NotificationCenter.default.publisher(for: .closeSoyehtPane)) { _ in
      guard navigation.destination == .agents, let paneId = client.selectedPaneId else { return }
      askToClosePane(paneId)
    }
  }

  private var appRail: some View {
    AppRail(
      client: client,
      destination: railDestination,
      onSelect: selectDestination,
      onSettings: {
        selectedUsageProvider = nil
        showPreferences = true
      },
      onUsageDetails: { provider in
        selectedUsageProvider = provider
        showPreferences = true
        client.refreshUsageOnDetailsClick(provider)
      })
  }

  @ViewBuilder private func workspaceContent(viewportSize: CGSize) -> some View {
    switch navigation.destination {
    case .tasks:
      if let workspaceId = selectedTaskWorkspaceId {
        TaskWorkspaceView(client: client, workspaceId: workspaceId, onOpenPane: openPane)
      } else {
        EmptyWorkspaceView(icon: "checklist", title: "No workspace selected")
      }
    case .agents:
      PaneGrid(
        client: client, webHost: webHost, workspaceId: selectedTaskWorkspaceId, mode: nil,
        viewportSize: viewportSize, layoutPersistenceEnabled: !slideShow.isPresenting,
        newPane: newPanePresentation, zoomedPaneId: zoom.shown(focused: client.selectedPaneId),
        onClose: askToClosePane, onNewPane: presentNewPane,
        onSplit: presentSplit, onTasks: showTasks)
    case .terminal:
      PaneGrid(
        client: client, webHost: webHost, workspaceId: selectedTaskWorkspaceId, mode: .terminal,
        viewportSize: viewportSize, layoutPersistenceEnabled: !slideShow.isPresenting,
        onClose: askToClosePane, onNewPane: presentNewPane,
        onSplit: presentSplit, onTasks: showTasks)
    case .editor:
      PaneGrid(
        client: client, webHost: webHost, workspaceId: selectedTaskWorkspaceId, mode: .editor,
        viewportSize: viewportSize, layoutPersistenceEnabled: !slideShow.isPresenting,
        onClose: askToClosePane, onNewPane: presentNewPane,
        onSplit: presentSplit, onTasks: showTasks)
    case .web:
      WebWorkspace(
        client: client, webHost: webHost, workspaceId: selectedTaskWorkspaceId,
        viewportSize: viewportSize,
        onClose: askToClosePane, onNewPane: presentNewPane, onSplit: presentSplit,
        onTasks: showTasks)
    case .phone:
      phoneWorkspace
    case .texts, .presentations, .screenplays:
      if let workspaceId = selectedTaskWorkspaceId,
        let section = navigation.destination.writingSection
      {
        WritingSectionView(
          client: client, workspaceId: workspaceId, section: section,
          onOpen: { paneId in
            client.select(paneId)
            navigation.select(.agents)
          })
      } else {
        EmptyWorkspaceView(icon: "text.book.closed", title: "No workspace selected")
      }
    }
  }

  private func selectWorkspace(_ workspaceId: String) {
    newPaneDraft = nil
    taskWorkspaceId = workspaceId
    if let pane = client.panes(in: workspaceId).first {
      client.select(pane.paneId)
    }
  }
  /// What the person is asked before the pane they chose to close goes (`PaneClosePolicy`,
  /// shared with the iPhone): a process asks, a document only while it holds unsaved changes.
  private var paneCloseQuestion: CloseConfirmation? {
    paneToClose.flatMap { client.closeConfirmation(forPane: $0) }
  }
  private func askToClosePane(_ paneId: String) {
    if client.closeConfirmation(forPane: paneId) == nil {
      closePane(paneId)
    } else {
      paneToClose = paneId
    }
  }
  private func closePane(_ paneId: String) {
    Task { @MainActor in await client.closePaneSavingEdits(paneId) }
  }
  /// What the person is asked before the workspace they chose to close goes. A workspace with no
  /// pane has nothing to lose and closes at once (`PaneClosePolicy`, shared with the iPhone).
  private var workspaceCloseQuestion: CloseConfirmation? {
    workspaceToClose.flatMap { client.closeConfirmation(forWorkspace: $0) }
  }
  private func askToCloseWorkspace(_ workspaceId: String) {
    if client.closeConfirmation(forWorkspace: workspaceId) == nil {
      closeWorkspace(workspaceId)
    } else {
      workspaceToClose = workspaceId
    }
  }
  private func closeWorkspace(_ workspaceId: String) {
    let order = client.workspaces.map(\.workspaceId)
    let wasSelected = selectedTaskWorkspaceId == workspaceId
    let replacement = WorkspaceTabStripPolicy.selectionAfterClosing(
      workspaceId: workspaceId, orderedWorkspaceIds: order)
    if wasSelected {
      if let replacement {
        selectWorkspace(replacement)
      } else {
        taskWorkspaceId = nil
        client.select(nil)
      }
    }
    Task { @MainActor in
      let closed = await client.closeWorkspaceReportingFailure(workspaceId)
      if !closed, wasSelected, client.workspaces.contains(where: { $0.workspaceId == workspaceId })
      {
        selectWorkspace(workspaceId)
      }
    }
  }
  private func showTasks() {
    taskWorkspaceId = selectedTaskWorkspaceId
    selectDestination(.tasks)
  }
  private func beginPairing() {
    client.beginPairing()
    showPairing = true
  }
  /// A sheet, an alert or a question is over the window: the pane keys wait for it.
  private var sheetShown: Bool {
    showPairing || showPreferences || paneToClose != nil || workspaceToClose != nil
      || deviceToRevoke != nil
  }

  private func presentNewPane() {
    zoom.leave()
    do {
      let workspaceId = selectedTaskWorkspaceId
      let snapshot = try workspaceId.map(layoutSnapshot)
      newPaneDraft = NewPaneDraft(
        workspaceId: workspaceId,
        insertion: PaneLayoutProvisionalInsertion(
          baseTree: snapshot?.state.tree,
          placeholder: PaneLayoutLeaf(paneId: newPanePlaceholderId(), kind: .terminal),
          placement: .arranged(rule: snapshot?.state.insertionRule ?? .initialByType)))
      client.refreshHarnesses()
      navigation.select(.agents)
    } catch {
      client.problem = "Couldn't open the new pane chooser. The layout was not changed."
    }
  }
  /// A split opens a pane beside the pane at once, as tmux does (`PaneSplitPolicy`); only a
  /// writing pane asks what its companion is.
  private func presentSplit(_ paneId: String, _ axis: PaneSplitAxis) {
    zoom.leave()
    guard let anchor = client.panes.first(where: { $0.paneId == paneId }) else { return }
    guard PaneSplitPolicy.kind(splitting: anchor) != .chooser else {
      presentSplitChooser(anchor, axis)
      return
    }
    newPaneDraft = nil
    Task { @MainActor in
      do {
        try await client.split(
          paneId, axis: axis == .columns ? .horizontal : .vertical,
          sizing: MacPaneLayoutMetrics.sizing)
      } catch {
        client.problem = "Couldn't split the pane. The layout was not changed."
      }
    }
  }
  private func presentSplitChooser(_ anchor: Pane, _ axis: PaneSplitAxis) {
    let paneId = anchor.paneId
    do {
      let snapshot = try layoutSnapshot(anchor.workspaceId)
      newPaneDraft = NewPaneDraft(
        workspaceId: anchor.workspaceId,
        insertion: PaneLayoutProvisionalInsertion(
          baseTree: snapshot.state.tree,
          placeholder: PaneLayoutLeaf(paneId: newPanePlaceholderId(), kind: .terminal),
          placement: .split(
            anchorPaneId: paneId, axis: axis == .columns ? .horizontal : .vertical)))
      client.select(paneId)
      client.refreshHarnesses()
      navigation.select(.agents)
    } catch {
      client.problem = "Couldn't open the split chooser. The layout was not changed."
    }
  }
  private func completeNewPane(_ newPaneId: String, _ kind: PaneLayoutKind) {
    guard let draft = newPaneDraft else { return }
    defer { newPaneDraft = nil }
    guard case .split = draft.insertion.placement, let workspaceId = draft.workspaceId else {
      return
    }
    do {
      let companionWritingPaneId: String?
      if kind == .agent, case .split(let anchorPaneId, _) = draft.insertion.placement,
        client.panes.first(where: { $0.paneId == anchorPaneId })?.mode == .writing
      {
        companionWritingPaneId = anchorPaneId
      } else {
        companionWritingPaneId = nil
      }
      try client.paneLayouts.commit(
        tree: draft.completedTree(
          paneId: newPaneId, kind: kind,
          companionWritingPaneId: companionWritingPaneId),
        workspaceId: workspaceId)
    } catch {
      client.problem = "Couldn't split the pane. The new pane is still available."
    }
  }
  private var newPanePresentation: NewPanePlaceholderPresentation? {
    guard let draft = newPaneDraft else { return nil }
    return NewPanePlaceholderPresentation(
      draft: draft,
      onKindChange: { kind in
        guard newPaneDraft?.placeholderPaneId == draft.placeholderPaneId else { return }
        newPaneDraft?.select(kind: kind)
      },
      onCancel: { newPaneDraft = nil },
      onCreated: completeNewPane)
  }
  private func layoutSnapshot(_ workspaceId: String) throws -> PaneLayoutReconciliation {
    try client.paneLayouts.reconciledPresentation(
      for: workspaceId,
      livePanes: client.layoutPanes(client.panes(in: workspaceId)),
      sizing: MacPaneLayoutMetrics.sizing)
  }
  private func newPanePlaceholderId() -> String {
    "local-new-pane-\(UUID().uuidString.lowercased())"
  }
  private var webPaneKeys: [WebPaneKey] {
    let needed = neededWebSessions
    return client.panes(mode: .web).map {
      WebPaneKey($0, needsSession: needed.contains($0.paneId))
    }
  }

  private var neededWebSessions: Set<String> {
    WebSessionLifecycle.needed(
      panes: client.panes(mode: .web), shownWorkspaceId: selectedTaskWorkspaceId,
      destination: navigation.destination)
  }

  /// Another machine's questions say which machine they are about, which is a later slice.
  private func observeAttention() { attentionNotifications.observe(machines.local) }

  private func reconcileWebSessions() {
    // A remote engine is shown, never obeyed: no web view is drawn on its word.
    guard client.drawsWebPanes else { return }
    webHost.reconcile(
      client.panes(mode: .web), shownWorkspaceId: selectedTaskWorkspaceId,
      destination: navigation.destination)
  }

  private var selectedTaskWorkspaceId: String? {
    taskWorkspaceId ?? selectedOutline?.workspaceId ?? client.workspaces.first?.workspaceId
  }
  /// Where the selected pane is; the window does not run again for its state or its phrase.
  private var selectedOutline: PaneOutline? { client.paneOutline(of: client.selectedPaneId) }
  private var railDestination: WorkspaceDestination {
    guard navigation.destination == .agents, selectedOutline?.mode == .writing,
      let section = selectedOutline?.writingSection
    else { return navigation.destination }
    return section.destination
  }
  private func openPane(_ paneId: String) {
    client.select(paneId)
    navigation.select(.agents)
  }

  private func openNeedsYouRow(_ row: NeedsYouRow) {
    taskWorkspaceId = row.workspaceId
    navigation.select(.agents)
    client.select(row.paneId)
  }

  private func openPendingAgentAttention() {
    guard let route = attentionNotifications.pendingRoute else { return }
    // The question is the local engine's: its window is shown first.
    if client.remote.isRemote { return machines.select(.local) }
    guard client.connected else { return }
    guard
      client.agentAttentionContains(
        workspaceId: route.workspaceId, paneId: route.paneId, identity: route.requestIdentity)
    else {
      attentionNotifications.clearPendingRoute()
      return
    }
    taskWorkspaceId = route.workspaceId
    navigation.select(.agents)
    client.select(route.paneId)
    NSApp.activate(ignoringOtherApps: true)
    NSApp.windows.first(where: \.isVisible)?.makeKeyAndOrderFront(nil)
    attentionNotifications.clearPendingRoute()
  }
  private func openFileReference(workspaceId: String, reference: FilePathReference) {
    Task { @MainActor in
      do {
        _ = try await client.openEditorFile(
          workspaceId: workspaceId, path: reference.path, line: reference.line,
          column: reference.column)
        taskWorkspaceId = workspaceId
        navigation.select(.editor)
      } catch {
        client.reportEditorOpenFailure(error, workspaceId: workspaceId, path: reference.path)
        if client.editorOpenRefusal(in: workspaceId) != nil {
          taskWorkspaceId = workspaceId
          navigation.select(.editor)
        }
      }
    }
  }
  private func openWebLink(workspaceId: String, url: URL) {
    switch webLinkPreferences.destination(for: url.absoluteString) {
    case .soyeht(let target):
      Task { @MainActor in
        do {
          _ = try await client.openWeb(workspaceId: workspaceId, url: target.absoluteString)
          taskWorkspaceId = workspaceId
          navigation.select(.web)
        } catch { client.problem = error.localizedDescription }
      }
    case .system(let target):
      client.openSystemLink(target) { NSWorkspace.shared.open($0) }
    case nil: client.problem = "Only HTTP and HTTPS links can be opened."
    }
  }
  private func selectDestination(_ destination: WorkspaceDestination) {
    if destination == .phone && !client.canOpenPairing { return }
    if destination == .web && client.remote.isRemote { return }
    navigation.select(destination)
    if destination != .agents { newPaneDraft = nil }
  }
  private var pairing: some View {
    ScrollView { pairingContent }.macSheetSurface(.pairing).background(MacTheme.canvas)
  }
  private var pairingContent: some View {
    VStack(spacing: 20) {
      Text(PairingCopy.continueTitle).font(MacTheme.chrome(24, weight: .semibold))
      let guidance = client.pairingGuidance
      Text(guidance.text)
        .multilineTextAlignment(.center)
        .foregroundStyle(guidance.isProblem ? MacTheme.danger : MacTheme.secondary)
      if let code = client.pairCode, let image = qr(code.qr ?? code.uri) {
        Image(nsImage: image).interpolation(.none).resizable().frame(width: 260, height: 260)
          .padding(MacTheme.Space.x16)
          .background(
            MacTheme.onAccent, in: RoundedRectangle(cornerRadius: MacTheme.Radius.control))
        Text("Code valid for 10 minutes.").font(MacTheme.chrome(MacTheme.TypeScale.caption))
          .foregroundStyle(MacTheme.secondary)
      } else {
        ProgressView().frame(width: 292, height: 292)
      }
      if let request = client.pairRequests.first {
        PairApprovalView(request: request) { approve in
          client.decidePairing(request, approve: approve)
          if approve { showPairing = false }
        }
      }
      if !client.devices.isEmpty {
        VStack(alignment: .leading, spacing: 12) {
          Text(PairingCopy.pairedDevicesTitle)
            .font(MacTheme.chrome(MacTheme.TypeScale.subheading, weight: .bold))
          ForEach(client.devices, id: \.deviceId) { device in
            HStack {
              Label(device.name, systemImage: "iphone")
              Spacer()
              Button("Revoke", role: .destructive) { deviceToRevoke = device.deviceId }
            }
          }
        }.padding(.vertical, 12)
      }
      Button("Close") { showPairing = false }.buttonStyle(.paneSecondary)
    }.padding(32).frame(maxWidth: .infinity).background(MacTheme.canvas).foregroundStyle(
      MacTheme.ink
    )
    .confirmationDialog(
      PairingCopy.revokeQuestion,
      isPresented: Binding(
        get: { deviceToRevoke != nil }, set: { if !$0 { deviceToRevoke = nil } })
    ) {
      Button("Revoke", role: .destructive) {
        if let id = deviceToRevoke { client.revokeDevice(id) }
        deviceToRevoke = nil
      }
      Button("Cancel", role: .cancel) { deviceToRevoke = nil }
    } message: {
      Text("Connections will close. Access will require pairing again.")
    }
  }

  private var phoneWorkspace: some View {
    VStack(alignment: .leading, spacing: MacTheme.Space.x18) {
      HStack {
        VStack(alignment: .leading, spacing: MacTheme.Space.x4) {
          Text(PairingCopy.devices)
            .font(MacTheme.chrome(MacTheme.TypeScale.heading, weight: .bold))
          Text("Paired devices can continue every workspace.")
            .font(MacTheme.chrome(MacTheme.TypeScale.caption))
            .foregroundStyle(MacTheme.secondary)
        }
        Spacer()
        Button(PairingCopy.pairButton, action: beginPairing)
          .buttonStyle(NeoPillButtonStyle(accent: true))
      }
      .frame(maxWidth: 760, alignment: .leading)
      if client.devices.isEmpty {
        EmptyWorkspaceView(icon: "iphone", title: PairingCopy.noPairedDevice)
      } else {
        VStack(spacing: MacTheme.Space.x10) {
          ForEach(client.devices, id: \.deviceId) { device in
            PairedPhoneRow(device: device)
          }
        }
        .frame(maxWidth: 760, alignment: .leading)
      }
    }
    .padding(EdgeInsets(top: 8, leading: 14, bottom: 6, trailing: 6))
    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
  }
  private func qr(_ value: String) -> NSImage? {
    let filter = CIFilter.qrCodeGenerator()
    filter.message = Data(value.utf8)
    guard let image = filter.outputImage,
      let cg = CIContext().createCGImage(image, from: image.extent)
    else { return nil }
    return NSImage(cgImage: cg, size: NSSize(width: cg.width, height: cg.height))
  }
}

private struct PairedPhoneRow: View {
  let device: Device
  @State private var showingFingerprint = false

  var body: some View {
    HStack(spacing: MacTheme.Space.x12) {
      Image(systemName: "iphone")
        .font(.system(size: 18, weight: .medium))
        .foregroundStyle(MacTheme.accent)
      VStack(alignment: .leading, spacing: MacTheme.Space.x2) {
        Text(device.name)
          .font(MacTheme.chrome(MacTheme.TypeScale.caption, weight: .bold))
        Button {
          showingFingerprint = true
        } label: {
          HStack(spacing: MacTheme.Space.x4) {
            Text(compactFingerprint)
              .font(MacTheme.mono(MacTheme.TypeScale.small))
            Image(systemName: "ellipsis.circle")
              .font(.system(size: MacTheme.TypeScale.small, weight: .medium))
          }
          .foregroundStyle(MacTheme.secondary)
        }
        .buttonStyle(.plain)
        .help("Show full device fingerprint")
        .accessibilityLabel("Show full fingerprint for \(device.name)")
        .popover(isPresented: $showingFingerprint, arrowEdge: .bottom) {
          VStack(alignment: .leading, spacing: MacTheme.Space.x8) {
            Text("Device fingerprint")
              .font(MacTheme.chrome(MacTheme.TypeScale.caption, weight: .bold))
            Text(device.fingerprint)
              .font(MacTheme.mono(MacTheme.TypeScale.small))
              .textSelection(.enabled)
          }
          .padding(MacTheme.Space.x16)
          .frame(width: 520, alignment: .leading)
        }
      }
      Spacer()
      Text(device.revoked ? "Revoked" : "Paired")
        .font(MacTheme.chrome(MacTheme.TypeScale.small, weight: .semibold))
        .foregroundStyle(device.revoked ? MacTheme.danger : MacTheme.success)
    }
    .padding(MacTheme.Space.x14)
    .neoRaised(radius: MacTheme.Radius.control, elevation: .chip)
  }

  private var compactFingerprint: String {
    guard device.fingerprint.count > 17 else { return device.fingerprint }
    return "\(device.fingerprint.prefix(8))…\(device.fingerprint.suffix(8))"
  }
}

struct AgentAttentionBadge: View {
  let count: Int
  /// What a screen reader says; the requests waiting unless the badge counts something else.
  var label: String?

  var body: some View {
    Text(count, format: .number)
      .font(MacTheme.chrome(MacTheme.TypeScale.micro, weight: .bold))
      .foregroundStyle(MacTheme.ink)
      .padding(.horizontal, MacTheme.Space.x6)
      .padding(.vertical, MacTheme.Space.x2)
      .background(MacTheme.warning, in: Capsule())
      .accessibilityLabel(label ?? AgentAttentionPolicy.waitingLabel(count: count))
  }
}

struct AgentWorkingDot: View {
  var body: some View {
    Circle().fill(MacTheme.accent)
      .frame(width: MacTheme.Space.x7, height: MacTheme.Space.x7)
      .accessibilityLabel("Agents working")
  }
}

private struct EmptyWorkspaceView: View {
  let icon: String
  let title: String

  var body: some View {
    VStack(spacing: MacTheme.Space.x18) {
      Image(systemName: icon)
        .font(.system(size: 42, weight: .light))
        .foregroundStyle(MacTheme.secondary)
      Text(title)
        .font(MacTheme.chrome(MacTheme.TypeScale.heading, weight: .bold))
    }
    .frame(maxWidth: .infinity, maxHeight: .infinity)
  }
}

/// The questions a person answers before a pane or a workspace they chose to close goes.
private struct CloseAlerts: ViewModifier {
  @Binding var paneToClose: String?
  @Binding var workspaceToClose: String?
  let paneQuestion: CloseConfirmation?
  let workspaceQuestion: CloseConfirmation?
  let closePane: (String) -> Void
  let closeWorkspace: (String) -> Void

  func body(content: Content) -> some View {
    content
      .alert(
        paneQuestion?.title ?? "",
        isPresented: Binding(get: { paneToClose != nil }, set: { if !$0 { paneToClose = nil } })
      ) {
        Button("Cancel", role: .cancel) { paneToClose = nil }
        Button(paneQuestion?.confirmTitle ?? "Close", role: .destructive) {
          if let id = paneToClose { closePane(id) }
          paneToClose = nil
        }
      } message: {
        Text(paneQuestion?.message ?? "")
      }
      .alert(
        workspaceQuestion?.title ?? "",
        isPresented: Binding(
          get: { workspaceQuestion != nil }, set: { if !$0 { workspaceToClose = nil } })
      ) {
        Button("Cancel", role: .cancel) { workspaceToClose = nil }
        Button(workspaceQuestion?.confirmTitle ?? "Close", role: .destructive) {
          if let id = workspaceToClose { closeWorkspace(id) }
          workspaceToClose = nil
        }
      } message: {
        Text(workspaceQuestion?.message ?? "")
      }
  }
}

private struct AskToClosePaneKey: EnvironmentKey {
  static let defaultValue: @MainActor @Sendable (String) -> Void = { _ in }
}

extension EnvironmentValues {
  /// Closes a pane the way its close button does: it asks first when `PaneClosePolicy` says so,
  /// and saves what was typed. Set by the workspace window, which shows the question.
  var askToClosePane: @MainActor @Sendable (String) -> Void {
    get { self[AskToClosePaneKey.self] }
    set { self[AskToClosePaneKey.self] = newValue }
  }
}
