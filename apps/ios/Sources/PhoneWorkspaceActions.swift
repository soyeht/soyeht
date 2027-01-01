import SoyehtClient
import SoyehtProtocol
import SwiftUI

/// What the person asked to do to the Mac's workspaces and panes from the sidebar. Setting it
/// opens the sheet, question or name field the action needs; `phoneWorkspaceActions` carries
/// it out.
enum PhoneWorkspaceAction: Hashable, Identifiable {
  case newPane(workspaceId: String?, directory: String? = nil)
  case newWorkspace
  case renameWorkspace(String)
  case avatar(workspaceId: String)
  case closePane(String)
  case closeWorkspace(String)

  var id: Self { self }
}

extension View {
  func phoneWorkspaceActions(
    client: EngineClient, selectedWorkspaceId: String?, blocked: Bool = false,
    action: Binding<PhoneWorkspaceAction?>, show paneId: Binding<String?>
  ) -> some View {
    modifier(
      PhoneWorkspaceActions(
        client: client, selectedWorkspaceId: selectedWorkspaceId, blocked: blocked, action: action,
        requestedPaneId: paneId))
  }
}

private struct PhoneWorkspaceActions: ViewModifier {
  let client: EngineClient
  let selectedWorkspaceId: String?
  let blocked: Bool
  @Binding var action: PhoneWorkspaceAction?
  /// Set to the pane a new pane or workspace opened, so the split shows it once it arrives.
  @Binding var requestedPaneId: String?
  @State private var newName = ""
  @State private var failedRename: (workspaceId: String, name: String)?
  @State private var paneToClose: AskedClose?
  @State private var workspaceToClose: AskedClose?

  func body(content: Content) -> some View {
    content
      .sheet(item: sheet) { item in
        switch item {
        case .newPane(let workspaceId, let directory):
          PhoneNewPaneSheet(
            client: client, workspaceId: workspaceId ?? selectedWorkspaceId,
            directory: directory
          ) {
            requestedPaneId = $0
          }
        case .newWorkspace:
          PhoneNewWorkspaceSheet(client: client) { workspace in
            action = .newPane(workspaceId: workspace.workspaceId, directory: workspace.path)
          }
        case .avatar(let workspaceId):
          PhoneAvatarSettingsSheet(client: client, workspaceId: workspaceId) { action = nil }
        default:
          EmptyView()
        }
      }
      .closeAlert($paneToClose, now: pendingPaneClose, close: closePane)
      .closeAlert($workspaceToClose, now: pendingWorkspaceClose, close: closeWorkspace)
      .alert("Rename workspace", isPresented: renaming, presenting: workspaceToRename) {
        workspace in
        TextField("Name", text: $newName)
        Button("Rename") { rename(workspace) }
        Button("Cancel", role: .cancel) {}
      }
      .alert("Could not complete", isPresented: failing) {
        Button("OK") { client.problem = nil }
      } message: {
        Text(client.problem ?? "")
      }
      .onChange(of: action) { _, next in
        switch next {
        case .closePane(let id):
          if !askToClosePane(id) { action = nil }
        case .closeWorkspace(let id):
          if !askToCloseWorkspace(id) { action = nil }
        case .renameWorkspace:
          if let workspace = workspaceToRename {
            newName =
              failedRename?.workspaceId == workspace.workspaceId
              ? failedRename?.name ?? workspace.name : workspace.name
          } else {
            action = nil
          }
        case .newPane, .newWorkspace, .avatar, nil:
          break
        }
      }
      .onChange(of: workspaceToRename != nil) { wasOpen, isOpen in
        if wasOpen, !isOpen { clearIfRenaming() }
      }
      .onChange(of: paneToClose != nil) { wasOpen, isOpen in
        if wasOpen, !isOpen, case .closePane = action { action = nil }
      }
      .onChange(of: workspaceToClose != nil) { wasOpen, isOpen in
        if wasOpen, !isOpen, case .closeWorkspace = action { action = nil }
      }
  }

  /// The sheet the action opens. Closing the sheet clears the action.
  private var sheet: Binding<PhoneWorkspaceAction?> {
    Binding(
      get: {
        switch action {
        case .newPane, .newWorkspace, .avatar: action
        default: nil
        }
      },
      set: { if $0 == nil { clearIfSheet() } })
  }

  private func clearIfSheet() {
    switch action {
    case .newPane, .newWorkspace, .avatar: action = nil
    default: break
    }
  }

  private var pendingPaneClose: PendingClose? {
    paneToClose.map { client.pendingClose(forPane: $0.id) }
  }

  private var pendingWorkspaceClose: PendingClose? {
    workspaceToClose.map { client.pendingClose(forWorkspace: $0.id) }
  }

  private var workspaceToRename: Workspace? {
    guard case .renameWorkspace(let id) = action else { return nil }
    return client.workspaces.first { $0.workspaceId == id }
  }

  private var alertOpen: Bool {
    paneToClose != nil || workspaceToClose != nil || workspaceToRename != nil
  }

  private var renaming: Binding<Bool> {
    Binding(get: { workspaceToRename != nil }, set: { if !$0 { clearIfRenaming() } })
  }

  private func clearIfRenaming() {
    if case .renameWorkspace = action { action = nil }
  }

  /// A problem waits for the alert or the sheet that is up: only one can be on screen.
  private var failing: Binding<Bool> {
    Binding(
      get: { client.problem != nil && !alertOpen && sheet.wrappedValue == nil && !blocked },
      set: { if !$0 { client.problem = nil } })
  }

  private func askToClosePane(_ paneId: String) -> Bool {
    guard !client.actionsInFlight.contains(EngineClient.closePaneKey(paneId)) else {
      return false
    }
    if let question = client.closeConfirmation(forPane: paneId) {
      paneToClose = AskedClose(id: paneId, question: question)
      return true
    }
    closePane(paneId, answered: nil)
    return false
  }

  private func askToCloseWorkspace(_ workspaceId: String) -> Bool {
    guard !client.actionsInFlight.contains(EngineClient.closeWorkspaceKey(workspaceId)) else {
      return false
    }
    if let question = client.closeConfirmation(forWorkspace: workspaceId) {
      workspaceToClose = AskedClose(id: workspaceId, question: question)
      return true
    }
    closeWorkspace(workspaceId, answered: nil)
    return false
  }

  private func closePane(_ paneId: String, answered question: CloseConfirmation?) {
    Task { await client.closePaneSavingEdits(paneId, answered: question) }
  }

  private func closeWorkspace(_ workspaceId: String, answered question: CloseConfirmation?) {
    Task { await client.closeWorkspaceReportingFailure(workspaceId, answered: question) }
  }

  private func rename(_ workspace: Workspace) {
    action = nil
    let id = workspace.workspaceId
    guard let name = WorkspaceNaming.submission(newName, current: workspace.name) else {
      if failedRename?.workspaceId == id { failedRename = nil }
      return
    }
    Task {
      do {
        try await client.renameWorkspace(id, to: name)
        if failedRename?.workspaceId == id { failedRename = nil }
      } catch {
        failedRename = (id, name)
        client.problem = "Couldn't rename the workspace."
      }
    }
  }
}

/// The "+" of the sidebar: a pane in the workspace on screen, or a workspace for a new folder.
struct PhoneAddMenu: View {
  @Binding var action: PhoneWorkspaceAction?

  var body: some View {
    Menu {
      Button {
        action = .newPane(workspaceId: nil)
      } label: {
        Label("New Pane", systemImage: "plus.rectangle.on.rectangle")
      }
      .accessibilityIdentifier("sidebar-new-pane")
      Button {
        action = .newWorkspace
      } label: {
        Label("New Workspace", systemImage: "folder.badge.plus")
      }
      .accessibilityIdentifier("sidebar-new-workspace")
    } label: {
      Image(systemName: "plus")
    }
    .accessibilityLabel("New")
    .accessibilityIdentifier("sidebar-add")
  }
}

/// A workspace's name in the sidebar, with the actions that belong to it.
struct PhoneWorkspaceHeader: View {
  let workspace: Workspace
  let offersAvatar: Bool
  @Binding var action: PhoneWorkspaceAction?

  var body: some View {
    HStack {
      Text(workspace.name)
      Spacer()
      Menu {
        Button {
          action = .newPane(workspaceId: workspace.workspaceId)
        } label: {
          Label("New Pane Here", systemImage: "plus.rectangle.on.rectangle")
        }
        Button {
          action = .renameWorkspace(workspace.workspaceId)
        } label: {
          Label("Rename", systemImage: "pencil")
        }
        if offersAvatar {
          Button {
            action = .avatar(workspaceId: workspace.workspaceId)
          } label: {
            Label("Avatar…", systemImage: "person.crop.square")
          }
        }
        Button(role: .destructive) {
          action = .closeWorkspace(workspace.workspaceId)
        } label: {
          Label("Close Workspace", systemImage: "xmark.circle")
        }
      } label: {
        Image(systemName: "ellipsis.circle")
      }
      .accessibilityLabel("\(workspace.name) actions")
      .accessibilityIdentifier("workspace-actions-\(workspace.workspaceId)")
    }
  }
}

extension View {
  /// The question a person answers before a pane or a workspace they chose to close goes.
  fileprivate func closeAlert(
    _ asked: Binding<AskedClose?>, now: PendingClose?,
    close: @escaping (String, CloseConfirmation?) -> Void
  ) -> some View {
    alert(
      asked.wrappedValue?.question.title ?? "",
      isPresented: Binding(
        get: { asked.wrappedValue != nil }, set: { if !$0 { asked.wrappedValue = nil } }),
      presenting: asked.wrappedValue
    ) { shown in
      Button("Cancel", role: .cancel) {}
      Button(shown.question.confirmTitle, role: .destructive) { close(shown.id, shown.question) }
    } message: {
      Text($0.question.message)
    }
    .settlesClose(asked, now: now, close: close)
  }
}
