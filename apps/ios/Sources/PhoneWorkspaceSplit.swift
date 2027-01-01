import SoyehtClient
import SoyehtProtocol
import SwiftUI

/// The paired Mac's workspaces and panes. Regular width keeps the sidebar next to the
/// selected pane; compact width (iPhone, narrow Split View) collapses to the list and pushes
/// the pane on top of it.
struct PhoneWorkspaceSplit<Status: View, Options: View>: View {
  let client: EngineClient
  /// A pane a tapped notification asked for; shown once the Mac state has it.
  @Binding var requestedPaneId: String?
  var homeSheetOpen = false
  var dismissHomeSheets: () -> Void = {}
  /// Shown in the sidebar while the Mac state is not synchronized, and in place of the pane once
  /// the computer refused this device.
  @ViewBuilder let status: (PairedDeviceStatus) -> Status
  @ViewBuilder let options: () -> Options

  @Environment(\.horizontalSizeClass) private var sizeClass
  @Environment(\.scenePhase) private var scenePhase
  @State private var selection: String?
  @State private var paneToOpen: String?
  @State private var reconcilingSelection = false
  @State private var createdPaneId: String?
  @State private var dismissCoversTick = 0
  @State private var columns = NavigationSplitViewVisibility.all
  @State private var action: PhoneWorkspaceAction?
  @FocusState private var sidebarFocused: Bool

  private var sections: [PaneSidebarSection] {
    PaneSidebarSection.sections(workspaces: client.workspaces, panes: client.panes)
  }
  private var fillsDetail: Bool { sizeClass == .regular }
  private var selectedWorkspaceId: String? {
    selection.flatMap { client.pane($0)?.workspaceId }
  }
  private var hasBlockingSheet: Bool {
    client.projectTrustSheet(selected: selectedWorkspaceId) != nil || action != nil
  }

  var body: some View {
    let sections = sections
    let order = PaneSidebarOrder(sections)
    let screens = PairedDeviceScreens(client, selection: selection)
    NavigationSplitView(columnVisibility: $columns) {
      Group {
        if let waiting = screens.home { status(waiting) } else { sidebar(sections) }
      }
      .phoneHomeColumn()
      .toolbar {
        ToolbarItemGroup(placement: .topBarTrailing) {
          if client.connected { PhoneAddMenu(action: $action) }
          options()
        }
      }
    } detail: {
      switch screens.detail {
      case .pane(let paneId):
        detail(of: paneId)
          .toolbar {
            reviewTrustButton(paneId)
            closePaneButton(paneId)
          }
      case .status(let refused):
        status(refused)
          .frame(maxWidth: .infinity, maxHeight: .infinity)
          .background(PhonePalette.canvas.ignoresSafeArea())
          .foregroundStyle(PhonePalette.ink)
      case .choosePane:
        ContentUnavailableView(
          "Choose a pane", systemImage: "sidebar.left",
          description: Text("Pick a pane in the sidebar to drive it here.")
        )
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(PhonePalette.canvas.ignoresSafeArea())
      }
    }
    // Keep the pane beside the sidebar in portrait too, instead of dimmed under an overlay.
    .navigationSplitViewStyle(.balanced)
    .onChange(of: order, initial: true) { previous, current in
      reconcile(current, previous: previous)
      showRequestedPane()
    }
    .onChange(of: selection) { previous, paneId in
      if paneId == nil, let previous, client.selectedPaneId == previous { client.select(nil) }
      if reconcilingSelection {
        reconcilingSelection = false
      } else {
        paneToOpen = paneId.flatMap { client.pane($0)?.mode == .writing ? $0 : nil }
      }
    }
    .onChange(of: createdPaneId) { showRequestedPane() }
    .onChange(of: requestedPaneId) { showRequestedPane() }
    .onChange(of: scenePhase) { _, phase in
      if phase == .active { showRequestedPane() }
    }
    .onChange(of: homeSheetOpen) { _, open in
      if !open { showRequestedPane() }
    }
    .onChange(of: hasBlockingSheet) { _, blocked in
      if !blocked { showRequestedPane() }
    }
    .onChange(of: fillsDetail) { reconcile(order, previous: order) }
    // The state arrives before the connection is declared up: a pane that closed while the
    // device was away is dropped here, once the list can be trusted again.
    .onChange(of: client.connected) {
      reconcile(order, previous: order)
      showRequestedPane()
    }
    .environment(\.phoneDismissCoversTick, dismissCoversTick)
    .focusedSceneValue(
      \.phonePaneNavigation,
      client.connected && !homeSheetOpen && !hasBlockingSheet
        ? navigation(order, sections: sections) : nil
    )
    .phoneWorkspaceActions(
      client: client,
      selectedWorkspaceId: selectedWorkspaceId,
      blocked: homeSheetOpen || client.projectTrustSheet(selected: selectedWorkspaceId) != nil,
      action: $action,
      show: $createdPaneId
    )
    .onChange(of: selectedWorkspaceId) { left, _ in
      if let left { client.projectTrust.leave(left) }
    }
    // One sheet at a time: the question waits until New Pane, Settings or the scanner has closed.
    .projectTrustSheet(
      client: client,
      selectedWorkspaceId: action == nil && !homeSheetOpen ? selectedWorkspaceId : nil)
  }

  /// The restricted marker: shown while the pane's folder is undecided or restricted, and opens
  /// "Trust this folder?" again.
  @ToolbarContentBuilder private func reviewTrustButton(_ paneId: String) -> some ToolbarContent {
    if let workspaceId = client.panes.first(where: { $0.paneId == paneId })?.workspaceId,
      client.projectTrust.isRestricted(workspaceId)
    {
      ToolbarItem(placement: .topBarTrailing) {
        Button {
          client.projectTrust.requestReview(workspaceId)
        } label: {
          Label(ProjectTrustPresentation.restrictedNote, systemImage: "lock.shield")
        }
        .accessibilityIdentifier("restricted-folder")
      }
    }
  }

  /// Closes the pane on screen. A document closes from its own menu.
  @ToolbarContentBuilder private func closePaneButton(_ paneId: String) -> some ToolbarContent {
    if client.connected, let pane = client.pane(paneId), pane.mode != .writing {
      ToolbarItem(placement: .topBarTrailing) {
        Button(role: .destructive) {
          action = .closePane(paneId)
        } label: {
          Label("Close Pane", systemImage: "xmark.circle")
        }
        .disabled(client.actionsInFlight.contains(EngineClient.closePaneKey(paneId)))
        .accessibilityIdentifier("close-pane")
      }
    }
  }

  /// A wide layout shows the selected pane's workspace as a board of panes side by side, with
  /// focus following the selection; the narrow layout shows the one pane.
  @ViewBuilder private func detail(of paneId: String) -> some View {
    if let pane = client.panes.first(where: { $0.paneId == paneId }),
      PaneBoardPolicy.usesBoard(
        regularWidth: fillsDetail,
        panes: client.layoutPanes(client.panes.filter { $0.workspaceId == pane.workspaceId }))
    {
      PhonePaneBoardView(
        client: client, workspaceId: pane.workspaceId, focusedPaneId: $selection, action: $action
      )
      .id(pane.workspaceId)
    } else {
      PhonePaneDetail(
        client: client, paneId: paneId, paneToOpen: $paneToOpen,
        onReturnToList: returnToList, onOpenAvatar: { action = .avatar(workspaceId: $0) }
      )
      .id(paneId)
    }
  }

  private func sidebar(_ sections: [PaneSidebarSection]) -> some View {
    List(selection: $selection) {
      if client.workspaces.isEmpty {
        ContentUnavailableView {
          Label("No workspaces", systemImage: "rectangle.split.2x1")
        } description: {
          Text("Open a folder on the computer to start here.")
        } actions: {
          Button("New Workspace") { action = .newWorkspace }
            .buttonStyle(.borderedProminent)
        }
        .listRowBackground(Color.clear)
      }
      ForEach(sections) { section in
        Section {
          ForEach(section.panes, id: \.paneId) { pane in
            NavigationLink(value: pane.paneId) { PhonePaneRow(pane: pane) }
              .listRowBackground(rowBackground(pane.paneId))
              .swipeActions(edge: .trailing) {
                Button(role: .destructive) {
                  action = .closePane(pane.paneId)
                } label: {
                  Label("Close", systemImage: "xmark")
                }
              }
              .contextMenu {
                Button(role: .destructive) {
                  action = .closePane(pane.paneId)
                } label: {
                  Label("Close Pane", systemImage: "xmark.circle")
                }
              }
          }
          if section.panes.isEmpty {
            Button("New pane in \(section.workspace.name)") {
              action = .newPane(workspaceId: section.workspace.workspaceId)
            }
            .listRowBackground(PhonePalette.face)
          }
        } header: {
          PhoneWorkspaceHeader(
            workspace: section.workspace, offersAvatar: client.engineOffers(.avatars),
            action: $action)
        }
      }
    }
    .scrollContentBackground(.hidden)
    .focused($sidebarFocused)
  }

  /// A custom row background hides the system highlight, so the selected row draws its own
  /// wherever the list and the pane are on screen together.
  private func rowBackground(_ paneId: String) -> Color {
    fillsDetail && selection == paneId ? PhonePalette.accent.opacity(0.18) : PhonePalette.face
  }

  private func returnToList() {
    selection = nil
    if fillsDetail { columns = .all }
  }

  /// Shows the pane a notification or the new-pane sheet asked for once the list has it: a new one
  /// can come after the answer that names it, and one that closed meanwhile never comes.
  private func showRequestedPane() {
    if let pane = createdPaneId, client.panes.contains(where: { $0.paneId == pane }) {
      showPane(pane)
      createdPaneId = nil
    }
    guard scenePhase == .active,
      let pane = requestedPaneId, client.panes.contains(where: { $0.paneId == pane })
    else { return }
    if homeSheetOpen {
      dismissHomeSheets()
      return
    }
    guard !hasBlockingSheet else { return }
    dismissCoversTick &+= 1
    showPane(pane)
    requestedPaneId = nil
  }

  private func showPane(_ paneId: String) {
    reconcilingSelection = false
    selection = paneId
    paneToOpen = client.pane(paneId)?.mode == .writing ? paneId : nil
  }

  private func reconcile(_ order: PaneSidebarOrder, previous: PaneSidebarOrder) {
    let next = order.reconciled(
      selection, previous: previous, preferred: client.selectedPaneId, fillsDetail: fillsDetail,
      connected: client.connected)
    guard next != selection else { return }
    reconcilingSelection = true
    selection = next
  }

  private func navigation(_ order: PaneSidebarOrder, sections: [PaneSidebarSection])
    -> PhonePaneNavigation
  {
    PhonePaneNavigation(
      workspaceNames: sections.map(\.workspace.name),
      step: { offset in
        if let pane = order.step(from: selection, by: offset) { selection = pane }
      },
      showWorkspace: { index in
        guard sections.indices.contains(index) else { return }
        let left = client.paneToReturnTo(in: sections[index].workspace.workspaceId)?.paneId
        if let pane = order.pane(inWorkspaceAt: index, selection: selection, left: left) {
          selection = pane
        }
      },
      focusSidebar: {
        if fillsDetail { columns = .all } else { selection = nil }
        sidebarFocused = true
      })
  }
}

private struct PhonePaneRow: View {
  let pane: Pane

  var body: some View {
    Label {
      VStack(alignment: .leading, spacing: 5) {
        Text(pane.name).font(.system(.headline, design: .rounded))
        Text(pane.phrase).font(.caption).foregroundStyle(PhonePalette.secondary)
      }.padding(.vertical, 6)
    } icon: {
      Image(systemName: icon).foregroundStyle(PhonePalette.accent)
    }
  }

  private var icon: String {
    switch pane.mode {
    case .terminal: "terminal"
    case .agent: "bubble.left.and.bubble.right"
    case .editor: "doc.text"
    case .web: "globe"
    case .writing: "text.book.closed"
    }
  }
}

private struct PhoneDismissCoversTickKey: EnvironmentKey {
  static let defaultValue = 0
}

extension EnvironmentValues {
  var phoneDismissCoversTick: Int {
    get { self[PhoneDismissCoversTickKey.self] }
    set { self[PhoneDismissCoversTickKey.self] = newValue }
  }
}
