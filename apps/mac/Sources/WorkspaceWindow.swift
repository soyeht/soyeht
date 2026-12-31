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
  @Environment(PaneMenuAvailability.self) private var menu
  @Environment(EditorInputPreferences.self) private var editorPreferences
  @Bindable var client: EngineClient
  let machines: MachineRegistry
  let webHost: MacWebHost
  @State private var addingMachine = false
  @State private var navigation = WorkspaceNavigation()
  @State private var zoom = PaneZoom()
  @State private var paneToClose: AskedClose?
  @State private var workspaceToClose: AskedClose?
  @State private var newPaneDraft: NewPaneDraft?
  @State private var showPairing = false
  @State private var deviceToRevoke: (id: String, name: String)?
  @State private var selectedUsageProvider: UsageProvider?
  @State private var editorPaletteMode: EditorPaletteMode?
  @State private var slideShow = MacWritingSlideShowCoordinator()
  @State private var hostWindow = WorkspaceWindowRef()
  var body: some View {
    GeometryReader { geometry in
      workspaceChrome(windowSize: geometry.size)
        .environment(
          \.macSheetAvailableSize,
          PaneLayoutSize(width: geometry.size.width, height: geometry.size.height))
    }
    .background(MacTheme.window).foregroundStyle(MacTheme.ink).buttonStyle(.plain)
    .environment(\.terminalKeyboardInputEnabled, menu.keyboardOverlay == nil)
    .environment(\.askToClosePane, askToClosePane)
    .appSheet(isPresented: $showPairing, onDismiss: { client.clearPairCode() }) { pairing }
    .appSheet(isPresented: $addingMachine) {
      AddMachineSheet(machines: machines, close: { addingMachine = false })
    }
    .projectTrustSheet(client: client, selectedWorkspaceId: selectedTaskWorkspaceId)
    .avatarSettingsSheet(client: client, selectedWorkspaceId: selectedTaskWorkspaceId)
    .modifier(CloseQuestion(asked: $paneToClose, now: pendingPaneClose, close: closePane))
    .modifier(
      CloseQuestion(asked: $workspaceToClose, now: pendingWorkspaceClose, close: closeWorkspace)
    )
    // A failure can follow from a sheet that is still going.
    .questionSheet(
      QuestionTurns.shared.turn(of: client.problem.map(QuestionPresentation.problem))
    ) { _ in
      client.problem = nil
    }
    // What an overlay draws over the pane cards says so with `coversPanes`, or is a fact of
    // `PaneWindowFacts`: otherwise a click on it selects the pane beneath (ADR 0183).
    .overlay(alignment: .top) { MachineStripOverlay(machines: machines) }
    .overlay(alignment: .top) {
      if let workspaceId = selectedTaskWorkspaceId,
        let missing = client.missingWorkspaceFolder(in: workspaceId)
      {
        MissingWorkspaceFolderBanner(state: missing) { askToCloseWorkspace(workspaceId) }
          .coversPanes("missing-folder")
          .padding(.top, DesignTokens.Layout.topBarHeight + MacTheme.Space.x16)
      }
    }
    .overlay(alignment: .bottomTrailing) {
      if crashNotice.isShowing {
        CrashNoticeView().coversPanes("crash-notice").padding(MacTheme.Space.x18)
      }
    }
    .overlay(alignment: .bottom) {
      // The pairing sheet shows the same approval itself while it is open.
      if let request = client.pairRequests.first, !showPairing {
        PairApprovalView(request: request) { client.decidePairing(request, approve: $0) }
          .padding(MacTheme.Space.x20).frame(maxWidth: .infinity)
          .floatingSurface(.menu).coversPanes("pairing-request").macCover(.pairRequest)
          .padding(.bottom, 40)
      }
    }
    .windowOverlay(.preferences, in: menu) {
      PreferencesPanel(
        client: client, machines: machines, initialUsageProvider: selectedUsageProvider
      ) {
        menu.close(.preferences)
      }
      .onTapGesture {}
    }
    .windowOverlay(.editorPalette, in: menu) {
      EditorNavigationPalette(
        client: client, workspaceId: selectedTaskWorkspaceId, mode: paletteMode
      ).id(selectedTaskWorkspaceId)
    }
    .overlaysTakeTheKeyboard(menu)
    .onChange(of: newPaneFormShown) { _, shown in
      if shown { menu.open(.newPane) } else { menu.close(.newPane) }
    }
    .onChange(of: menu.newPaneForm) { _, up in
      // Escape closed it.
      if !up, newPaneFormShown { newPaneDraft = nil }
    }
    .background(EditorDoubleShiftMonitor { showPalette(.everywhere) })
    .background(WorkspaceWindowReader { hostWindow.window = $0 })
    .environment(
      \.filePathOpenAction,
      FilePathOpenAction(dialect: client.filePathDialect) { workspaceId, reference in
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
      showPreferences(usageOf: nil)
    }
    .onReceive(NotificationCenter.default.publisher(for: .toggleSoyehtAppBar)) { _ in
      navigation.toggleAppBar()
    }
    .onReceive(NotificationCenter.default.publisher(for: .selectSoyehtWorkspaceView)) { note in
      if let destination = note.object as? WorkspaceDestination { selectDestination(destination) }
    }
    .onReceive(NotificationCenter.default.publisher(for: .showSoyehtEditorPalette)) { note in
      showPalette(note.object as? EditorPaletteMode ?? .commands)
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
      // Escape ends the zoom; a terminal and a text field that take Escape never let it reach
      // here, and an overlay closes on it before any view sees it.
      zoom.escape(keyboardOwnsIt: false)
    }
    .modifier(NeedsYouHost(client: client, onOpen: openNeedsYouRow))
    .modifier(MoveSheetHost(client: client, agentsPlace: navigation.destination == .agents))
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
          leadingInset: Double(DesignTokens.Layout.topBarLeadingInset)),
        width: Double(rowWidth))
      ZStack(alignment: .leading) {
        workspaceContent(viewportSize: contentSize)
          .frame(width: contentSize.width, height: contentSize.height)
          .offset(x: placement.paneLeading - horizontalInset + clearance)
        if navigation.appBarOpen {
          appRail
            .frame(width: MacPaneLayoutMetrics.railWidth, height: paneViewport.height)
            .background(placement.railOverlays ? MacTheme.window : Color.clear)  // halo shows
            .coversPanes("rail", when: placement.railOverlays)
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
    .modifier(
      PaneKeysHost(
        zoom: $zoom, client: client, workspaceId: selectedTaskWorkspaceId, viewport: contentSize,
        facts: paneFacts, onNew: presentNewPane, onSplit: { presentSplit($0, $1, on: contentSize) },
        onClose: askToClosePane)
    )
    .onReceive(NotificationCenter.default.publisher(for: .stepSoyehtWorkspace)) { note in
      if let by = note.object as? Int { stepWorkspace(by) }
    }
  }

  private var appRail: some View {
    AppRail(
      client: client,
      destination: railDestination,
      onSelect: selectDestination,
      onSettings: { showPreferences(usageOf: nil) },
      onUsageDetails: { provider in
        showPreferences(usageOf: provider)
        client.refreshUsageOnDetailsClick(provider)
      })
  }

  @ViewBuilder private func workspaceContent(viewportSize: CGSize) -> some View {
    let split = { (paneId: String, axis: PaneSplitAxis) in
      presentSplit(paneId, axis, on: viewportSize)
    }
    switch navigation.destination {
    case .tasks:
      if let workspaceId = selectedTaskWorkspaceId {
        TaskWorkspaceView(
          client: client, workspaceId: workspaceId, onOpenPane: openPane,
          onClose: { selectDestination(.agents) })
      } else {
        EmptyWorkspaceView(icon: "checklist", title: "No workspace selected")
      }
    case .agents:
      PaneGrid(
        client: client, machines: machines, webHost: webHost,
        workspaceId: selectedTaskWorkspaceId, mode: nil, viewportSize: viewportSize,
        layoutPersistenceEnabled: !slideShow.isPresenting,
        newPane: newPanePresentation, zoomedPaneId: zoom.shown(focused: client.selectedPaneId),
        onClose: askToClosePane, onNewPane: presentNewPane,
        onSplit: split, onTasks: showTasks)
    case .terminal:
      PaneGrid(
        client: client, machines: machines, webHost: webHost,
        workspaceId: selectedTaskWorkspaceId, mode: .terminal, viewportSize: viewportSize,
        layoutPersistenceEnabled: !slideShow.isPresenting,
        onClose: askToClosePane, onNewPane: presentNewPane,
        onSplit: split, onTasks: showTasks)
    case .editor:
      PaneGrid(
        client: client, machines: machines, webHost: webHost,
        workspaceId: selectedTaskWorkspaceId, mode: .editor, viewportSize: viewportSize,
        layoutPersistenceEnabled: !slideShow.isPresenting,
        onClose: askToClosePane, onNewPane: presentNewPane,
        onSplit: split, onTasks: showTasks)
    case .web:
      WebWorkspace(
        client: client, machines: machines, webHost: webHost,
        workspaceId: selectedTaskWorkspaceId, viewportSize: viewportSize,
        onClose: askToClosePane, onNewPane: presentNewPane, onSplit: split,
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
            // The answer selected it, unless the person went elsewhere while it was on its way.
            if client.selectedPaneId == paneId { navigation.select(.agents) }
          }
        ).id(workspaceId)
      } else {
        EmptyWorkspaceView(icon: "text.book.closed", title: "No workspace selected")
      }
    }
  }

  /// Gives the form up. The rule closes first, while the form is still drawn: the keyboard goes back
  /// from there.
  private func dropNewPane(choosing paneId: String? = nil) {
    menu.close(.newPane, choosing: paneId)
    newPaneDraft = nil
  }
  private func selectWorkspace(_ workspaceId: String) {
    dropNewPane(choosing: client.paneToReturnTo(in: workspaceId)?.paneId)
    client.selectWorkspace(workspaceId)
  }
  private func stepWorkspace(_ by: Int) {
    guard menu.allows(by > 0 ? .nextWorkspace : .previousWorkspace) else { return }
    let ids = client.workspaces.map(\.workspaceId)
    guard ids.count > 1 else { return }
    let current = selectedTaskWorkspaceId.flatMap { ids.firstIndex(of: $0) } ?? 0
    selectWorkspace(ids[((current + by) % ids.count + ids.count) % ids.count])
  }
  /// The close of a pane that waits for its answer. What asks is `PaneClosePolicy`, shared with
  /// the iPhone: a process asks, a document only while it holds unsaved changes.
  private var pendingPaneClose: PendingClose? {
    paneToClose.map { client.pendingClose(forPane: $0.id) }
  }
  private func askToClosePane(_ paneId: String) {
    guard !client.actionsInFlight.contains(EngineClient.closePaneKey(paneId)) else { return }
    if let question = client.closeConfirmation(forPane: paneId) {
      paneToClose = AskedClose(id: paneId, question: question)
      menu.asks(for: \.closingPane)
    } else {
      closePane(paneId, answered: nil)
    }
  }
  private func closePane(_ paneId: String, answered question: CloseConfirmation?) {
    menu.closePane(paneId, on: client, answered: question)
  }
  /// The close of a workspace that waits for its answer.
  private var pendingWorkspaceClose: PendingClose? {
    workspaceToClose.map { client.pendingClose(forWorkspace: $0.id) }
  }
  /// Asks before the workspace the person chose to close goes. A workspace with no pane has
  /// nothing to lose and closes at once (`PaneClosePolicy`, shared with the iPhone).
  private func askToCloseWorkspace(_ workspaceId: String) {
    guard !client.actionsInFlight.contains(WorkspaceTab.closeKey(workspaceId)) else { return }
    if let question = client.closeConfirmation(forWorkspace: workspaceId) {
      workspaceToClose = AskedClose(id: workspaceId, question: question)
      menu.asks(for: \.closingWorkspace)
    } else {
      closeWorkspace(workspaceId, answered: nil)
    }
  }
  private func closeWorkspace(_ workspaceId: String, answered question: CloseConfirmation?) {
    let key = WorkspaceTab.closeKey(workspaceId)
    guard !client.actionsInFlight.contains(key) else { return }
    let wasSelected = selectedTaskWorkspaceId == workspaceId
    let paneId = wasSelected ? client.selectedPaneId : nil
    if wasSelected {
      if let paneId { menu.paneCloses(paneId) }
      dropNewPane()
      client.leaveWorkspace(workspaceId)
    }
    let landed = selectedTaskWorkspaceId
    Task { @MainActor in
      let closed = await client.closeWorkspaceReportingFailure(
        workspaceId, answered: question)
      if !closed, wasSelected, selectedTaskWorkspaceId == landed,
        client.workspaces.contains(where: { $0.workspaceId == workspaceId })
      {
        selectWorkspace(workspaceId)
      }
      if let paneId { menu.paneGone(paneId) }
    }
  }
  private func showTasks() { selectDestination(.tasks) }
  private func beginPairing() {
    client.beginPairing()
    showPairing = true
    menu.asks(for: \.pairing)
  }
  /// What `PaneMenuAvailability` is told about this window.
  private var paneFacts: PaneWindowFacts {
    var facts = PaneWindowFacts(destination: navigation.destination)
    facts.pairing = showPairing
    facts.closingPane = paneToClose != nil
    facts.closingWorkspace = workspaceToClose != nil
    facts.revokingDevice = deviceToRevoke != nil
    if case .answers = machines.engineInView { facts.engineAnswers = true }
    facts.hasPanes = selectedTaskWorkspaceId.map { !client.panes(in: $0).isEmpty } ?? false
    facts.workspaceCount = client.workspaces.count
    if selectedOutline?.workspaceId == selectedTaskWorkspaceId {
      facts.selectedPaneId = client.selectedPaneId
    }
    facts.unavailableDestinations = Set(
      WorkspaceDestination.allCases.filter { !client.allowsDestination($0) })
    return facts
  }

  /// As `PaneGrid` draws it: a chooser left for another workspace is not on screen.
  private var newPaneFormShown: Bool {
    guard let newPaneDraft, navigation.destination == .agents else { return false }
    return newPaneDraft.workspaceId == selectedTaskWorkspaceId
  }

  private func showPreferences(usageOf provider: UsageProvider?) {
    guard menu.overlay == nil, menu.open(.preferences) else { return }
    selectedUsageProvider = provider
  }
  private func showPalette(_ mode: EditorPaletteMode) {
    if menu.open(.editorPalette) { editorPaletteMode = mode }
  }
  /// What the palette searches while it is up. It closes itself by setting nil, after opening what
  /// was chosen: the selection may already be another pane.
  private var paletteMode: Binding<EditorPaletteMode?> {
    Binding(
      get: { menu.overlay == .editorPalette ? editorPaletteMode : nil },
      set: { mode in
        editorPaletteMode = mode
        if mode == nil { menu.close(.editorPalette, choosing: client.selectedPaneId) }
      })
  }

  private func presentNewPane() {
    guard menu.engineAnswers else { return }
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
      menu.open(.newPane)
      client.refreshHarnesses()
      navigation.select(.agents)
    } catch {
      client.problem = "Couldn't open the new pane chooser. The layout was not changed."
    }
  }
  /// A split opens a pane beside the pane at once, as tmux does (`PaneSplitPolicy`); only a
  /// writing pane asks what its companion is. A new shell starts at the size its half of the
  /// stage, `viewport`, gives it.
  private func presentSplit(_ paneId: String, _ axis: PaneSplitAxis, on viewport: CGSize) {
    let key = PaneCardHeader.splitKey(paneId)
    guard !client.actionsInFlight.contains(key),
      let anchor = client.panes.first(where: { $0.paneId == paneId })
    else { return }
    zoom.leave()
    let place = navigation.destination
    guard PaneSplitPolicy.kind(splitting: anchor, in: place) != .chooser else {
      presentSplitChooser(anchor, axis)
      return
    }
    dropNewPane()
    let room = MacPaneLayoutMetrics.newTerminalRoom(
      viewport: viewport, projectPanel: editorPreferences.projectPanel(for: anchor.workspaceId),
      terminalsOnly: place == .terminal)
    client.runOnce(key) {
      do {
        try await client.split(
          paneId, axis: axis == .columns ? .horizontal : .vertical,
          sizing: MacPaneLayoutMetrics.sizing, in: place, room: room)
      } catch {
        let reason = error.localizedDescription
        client.problem = "Couldn't split the pane. The layout was not changed: \(reason)"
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
      menu.open(.newPane, over: paneId)
      client.refreshHarnesses()
      navigation.select(.agents)
    } catch {
      client.problem = "Couldn't open the split chooser. The layout was not changed."
    }
  }
  private func completeNewPane(_ newPaneId: String, _ kind: PaneLayoutKind) {
    guard let draft = newPaneDraft else { return }
    menu.close(.newPane, choosing: newPaneId)
    defer { newPaneDraft = nil }
    guard case .split = draft.insertion.placement, let workspaceId = draft.workspaceId else {
      return
    }
    do {
      let companionWritingPaneId: String?
      if kind == .agent, case .split(let anchorPaneId, _) = draft.insertion.placement,
        client.panes.first(where: { $0.paneId == anchorPaneId })?.mode == .writing,
        draft.insertion.baseTree?.companion(ofWritingPane: anchorPaneId) == nil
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
      onCancel: { dropNewPane() },
      onCreated: { paneId, kind in
        // The form this pane was asked from may have given way to another.
        guard newPaneDraft?.placeholderPaneId == draft.placeholderPaneId else { return }
        completeNewPane(paneId, kind)
      })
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
    return client.panes(mode: .web).map { WebPaneKey($0, needsSession: needed.contains($0.paneId)) }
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

  private var selectedTaskWorkspaceId: String? { client.shownWorkspaceId }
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
    dropNewPane(choosing: row.paneId)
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
    if let overlay = menu.overlay {
      if overlay == .editorPalette { editorPaletteMode = nil }
      menu.close(overlay, choosing: route.paneId)
    }
    dropNewPane(choosing: route.paneId)
    navigation.select(.agents)
    client.select(route.paneId)
    NSApp.activate(ignoringOtherApps: true)
    if let window = hostWindow.window {
      if window.isMiniaturized { window.deminiaturize(nil) }
      window.makeKeyAndOrderFront(nil)
    }
    attentionNotifications.clearPendingRoute()
  }
  private func stillAt(_ workspaceId: String, _ section: WorkspaceDestination) -> Bool {
    client.shownWorkspaceId == workspaceId && navigation.destination == section
  }
  private func openFileReference(workspaceId: String, reference: FilePathReference) {
    let started = navigation.destination
    Task { @MainActor in
      do {
        _ = try await client.openEditorFile(
          workspaceId: workspaceId, path: reference.path, line: reference.line,
          column: reference.column)
        // Not when the person went elsewhere while the engine opened it.
        if stillAt(workspaceId, started) { selectDestination(.editor) }
      } catch {
        client.reportEditorOpenFailure(error, workspaceId: workspaceId, path: reference.path)
        if client.editorOpenRefusal(in: workspaceId) != nil, stillAt(workspaceId, started) {
          selectDestination(.editor)
        }
      }
    }
  }
  private func openWebLink(workspaceId: String, url: URL) {
    let webPanes = client.allowsDestination(.web)
    switch webLinkPreferences.destination(for: url.absoluteString, webPanes: webPanes) {
    case .soyeht where !webPanes: client.problem = "This address is on the other computer."
    case .soyeht(let target):
      let (key, started) = ("web:\(workspaceId):\(target.absoluteString)", navigation.destination)
      client.runOnce(key) {
        do {
          _ = try await client.openWeb(workspaceId: workspaceId, url: target.absoluteString)
          if stillAt(workspaceId, started) { selectDestination(.web) }
        } catch { client.problem = error.localizedDescription }
      }
    case .system(let target): client.openSystemLink(target) { NSWorkspace.shared.open($0) }
    case nil: client.problem = "Only HTTP and HTTPS links can be opened."
    }
  }
  private func selectDestination(_ destination: WorkspaceDestination) {
    guard client.allowsDestination(destination) else { return }
    if destination != .agents { dropNewPane() }
    navigation.select(destination)
  }
  private var pairing: some View {
    ScrollView { pairingContent }.macSheetSurface(.pairing).closesOnEscape(closePairing)
  }
  private var pairingContent: some View {
    VStack(spacing: 20) {
      Text(PairingCopy.continueTitle).font(
        MacTheme.ui(MacTheme.TypeScale.heading, weight: .semibold))
      let guidance = client.pairingGuidance
      let window = client.pairingSheetCode
      if window != .failed {
        Text(guidance.text)
          .multilineTextAlignment(.center)
          .foregroundStyle(guidance.isProblem ? MacTheme.danger : MacTheme.secondary)
      }
      if let code = client.pairCode, let image = qr(code.qr ?? code.uri) {
        Image(nsImage: image).interpolation(.none).resizable().frame(width: 260, height: 260)
          .padding(MacTheme.Space.x16)
          .background(
            MacTheme.onAccent, in: RoundedRectangle(cornerRadius: MacTheme.Radius.control))
        Text("Code valid for 10 minutes.").font(MacTheme.ui(MacTheme.TypeScale.caption))
          .foregroundStyle(MacTheme.secondary)
      } else if window != .failed {
        ProgressView().frame(width: 292, height: 292)
      }
      SheetFailureText(client.pairingStart, style: MacTheme.agentConversation)
      if client.pairCodeExpired {
        Button(PairingCopy.newCode) { client.beginPairing() }.buttonStyle(.floatingPrimary)
          .accessibilityIdentifier("pair-new-code")
      }
      SheetFailureText(client.pairingFailure, style: MacTheme.agentConversation)
      if let request = client.pairRequests.first {
        PairApprovalView(request: request) { approve in
          client.decidePairing(request, approve: approve, from: client.pairingFailure)
          if approve { closePairing() }
        }
      }
      if !client.devices.isEmpty {
        VStack(alignment: .leading, spacing: 12) {
          Text(PairingCopy.pairedDevicesTitle)
            .font(MacTheme.ui(MacTheme.TypeScale.body, weight: .semibold))
          ForEach(client.devices, id: \.deviceId) { device in
            HStack {
              Label(device.name, systemImage: "iphone")
              Spacer()
              Button(PairingCopy.revoke, role: .destructive) {
                deviceToRevoke = (device.deviceId, device.name)
              }
            }
          }
        }.padding(.vertical, 12)
      }
      Button("Close", action: closePairing).buttonStyle(.floatingSecondary)
    }.padding(32).frame(maxWidth: .infinity).foregroundStyle(
      MacTheme.ink
    )
    .questionSheet(
      deviceToRevoke.map { .revokingDevice(name: $0.name, about: $0.id) }
    ) { answer in
      let target = deviceToRevoke
      deviceToRevoke = nil
      if answer == .confirm, let target {
        client.revokeDevice(target.id, from: client.pairingFailure)
      }
    }
  }

  private func closePairing() {
    // Before the sheet leaves the screen, while it can still be told apart from one that stays.
    client.closePairingSheet()
    showPairing = false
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

struct AgentAttentionBadge: View {
  let count: Int
  /// What a screen reader says; the requests waiting unless the badge counts something else.
  var label: String?

  var body: some View {
    Text(count, format: .number)
      .font(MacTheme.chrome(MacTheme.TypeScale.micro, weight: .bold))
      .foregroundStyle(MacTheme.ink)
      .padding(.horizontal, MacTheme.Space.x6).padding(.vertical, MacTheme.Space.x2)
      .background(MacTheme.warning, in: Capsule())
      .accessibilityLabel(label ?? AgentAttentionPolicy.waitingLabel(count: count))
  }
}

struct AgentWorkingDot: View {
  var body: some View {
    Circle().fill(MacTheme.accent).frame(width: MacTheme.Space.x7, height: MacTheme.Space.x7)
      .accessibilityLabel("Agents working")
  }
}

private struct EmptyWorkspaceView: View {
  let icon: String
  let title: String

  var body: some View {
    VStack(spacing: MacTheme.Space.x18) {
      Image(systemName: icon).font(.system(size: 42, weight: .light))
        .foregroundStyle(MacTheme.secondary)
      Text(title).font(MacTheme.chrome(MacTheme.TypeScale.heading, weight: .bold))
    }
    .frame(maxWidth: .infinity, maxHeight: .infinity)
  }
}

/// The question a person answers before a pane or a workspace they chose to close goes.
private struct CloseQuestion: ViewModifier {
  @Binding var asked: AskedClose?
  let now: PendingClose?
  let close: (String, CloseConfirmation?) -> Void

  func body(content: Content) -> some View {
    content
      .questionSheet(asked.map { .closing($0.question, about: $0.id) }) { answer in
        let answered = asked
        asked = nil
        if answer == .confirm, let answered { close(answered.id, answered.question) }
      }
      .settlesClose($asked, now: now, close: close)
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
