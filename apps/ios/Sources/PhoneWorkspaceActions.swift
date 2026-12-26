import SoyehtClient
import SoyehtProtocol
import SwiftUI

/// What the person asked to do to the Mac's workspaces and panes from the sidebar. Setting it
/// opens the sheet, question or name field the action needs; `phoneWorkspaceActions` carries
/// it out.
enum PhoneWorkspaceAction: Hashable, Identifiable {
  case newPane(workspaceId: String?)
  case newWorkspace
  case renameWorkspace(String)
  case avatar(workspaceId: String)
  case closePane(String)
  case closeWorkspace(String)

  var id: Self { self }
}

extension View {
  func phoneWorkspaceActions(
    client: EngineClient, action: Binding<PhoneWorkspaceAction?>,
    show paneId: Binding<String?>
  ) -> some View {
    modifier(PhoneWorkspaceActions(client: client, action: action, requestedPaneId: paneId))
  }
}

private struct PhoneWorkspaceActions: ViewModifier {
  let client: EngineClient
  @Binding var action: PhoneWorkspaceAction?
  /// Set to the pane a new pane or workspace opened, so the split shows it once it arrives.
  @Binding var requestedPaneId: String?
  @State private var newName = ""

  func body(content: Content) -> some View {
    content
      .sheet(item: sheet) { item in
        switch item {
        case .newPane(let workspaceId):
          PhoneNewPaneSheet(client: client, workspaceId: workspaceId) { requestedPaneId = $0 }
        case .newWorkspace:
          PhoneNewWorkspaceSheet(client: client) { workspace in
            action = .newPane(workspaceId: workspace.workspaceId)
          }
        case .avatar(let workspaceId):
          PhoneAvatarSettingsSheet(client: client, workspaceId: workspaceId) { action = nil }
        default:
          EmptyView()
        }
      }
      .alert(
        closePrompt?.confirmation.title ?? "", isPresented: asking, presenting: closePrompt
      ) { prompt in
        Button("Cancel", role: .cancel) {}
        Button(prompt.confirmation.confirmTitle, role: .destructive) {
          carryOut(prompt.action, answered: prompt.confirmation)
        }
      } message: { prompt in
        Text(prompt.confirmation.message)
      }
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
        if let next, confirmation == nil { carryOutAtOnce(next) }
        if case .renameWorkspace = next {
          if let workspace = workspaceToRename {
            newName = workspace.name
          } else {
            action = nil
          }
        }
      }
      .onChange(of: alertOpen) { wasOpen, isOpen in
        if wasOpen, !isOpen { clearIfAlert() }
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

  private struct ClosePrompt {
    let action: PhoneWorkspaceAction
    let confirmation: CloseConfirmation
  }

  /// The question the close action asks first, or nil when it closes at once.
  private var confirmation: CloseConfirmation? {
    switch action {
    case .closePane(let id): client.closeConfirmation(forPane: id)
    case .closeWorkspace(let id): client.closeConfirmation(forWorkspace: id)
    default: nil
    }
  }

  private var closePrompt: ClosePrompt? {
    guard let action, let confirmation else { return nil }
    return ClosePrompt(action: action, confirmation: confirmation)
  }

  private var workspaceToRename: Workspace? {
    guard case .renameWorkspace(let id) = action else { return nil }
    return client.workspaces.first { $0.workspaceId == id }
  }

  private var alertOpen: Bool { closePrompt != nil || workspaceToRename != nil }

  private var asking: Binding<Bool> {
    Binding(get: { closePrompt != nil }, set: { if !$0 { clearIfAlert() } })
  }

  private var renaming: Binding<Bool> {
    Binding(get: { workspaceToRename != nil }, set: { if !$0 { clearIfAlert() } })
  }

  private func clearIfAlert() {
    switch action {
    case .closePane, .closeWorkspace, .renameWorkspace: action = nil
    default: break
    }
  }

  /// A problem waits for the alert or the sheet that is up: only one can be on screen.
  private var failing: Binding<Bool> {
    Binding(
      get: { client.problem != nil && !alertOpen && sheet.wrappedValue == nil },
      set: { if !$0 { client.problem = nil } })
  }

  private func carryOutAtOnce(_ next: PhoneWorkspaceAction) {
    switch next {
    case .closePane, .closeWorkspace: carryOut(next)
    default: break
    }
  }

  private func carryOut(
    _ next: PhoneWorkspaceAction?, answered question: CloseConfirmation? = nil
  ) {
    action = nil
    switch next {
    case .closePane(let id):
      Task { await client.closePaneSavingEdits(id, answered: question) }
    case .closeWorkspace(let id):
      Task { await client.closeWorkspaceReportingFailure(id, answered: question) }
    default:
      break
    }
  }

  private func rename(_ workspace: Workspace) {
    action = nil
    guard let name = WorkspaceNaming.submission(newName, current: workspace.name) else { return }
    let id = workspace.workspaceId
    Task {
      do {
        try await client.renameWorkspace(id, to: name)
      } catch {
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
