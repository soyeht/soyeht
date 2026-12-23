import SoyehtProtocol
import SwiftUI

/// The question of the "Trust this folder?" sheet, with what drawing it needs.
public struct ProjectTrustAsking {
  /// An answer is on its way to the engine: the buttons wait.
  public let answering: Bool
  public let answer: @MainActor (ProjectTrustChoice) -> Void
}

/// What the sheet says in place of the question when the engine did not record the answer.
public struct ProjectTrustFailed {
  public let notice: ProjectTrustNotice
  public let close: @MainActor () -> Void
}

/// How a platform draws the parts of the sheet.
@MainActor public protocol ProjectTrustLook {
  associatedtype Folder: View
  associatedtype Question: View
  associatedtype Failure: View

  func folder(_ path: Text) -> Folder
  @ViewBuilder func question(_ asking: ProjectTrustAsking) -> Question
  @ViewBuilder func failure(_ failed: ProjectTrustFailed) -> Failure
}

/// The sheet without its looks: which of its two states is up for the workspace on screen, under
/// the folder's path, and what its buttons do.
public struct ProjectTrustSheetFlow<Look: ProjectTrustLook>: View {
  let client: EngineClient
  let selectedWorkspaceId: String?
  let look: Look
  @State private var answering = false

  public init(client: EngineClient, selectedWorkspaceId: String?, look: Look) {
    self.client = client
    self.selectedWorkspaceId = selectedWorkspaceId
    self.look = look
  }

  public var body: some View {
    // Read here, so the sheet on screen redraws when the outcome replaces the question.
    switch client.projectTrustSheet(selected: selectedWorkspaceId) {
    case .question(let workspaceId):
      folder(of: workspaceId)
      look.question(
        ProjectTrustAsking(answering: answering, answer: { answer($0, of: workspaceId) }))
    case .notRecorded(let notice):
      folder(of: notice.workspaceId)
      look.failure(
        ProjectTrustFailed(
          notice: notice,
          close: { client.closeProjectTrustSheet(selected: selectedWorkspaceId) }))
    case nil: EmptyView()
    }
  }

  @ViewBuilder private func folder(of workspaceId: String) -> some View {
    if let path = client.workspaceFolder(workspaceId) {
      look.folder(Text(path)).lineLimit(2).truncationMode(.middle)
    }
  }

  private func answer(_ choice: ProjectTrustChoice, of workspaceId: String) {
    answering = true
    Task {
      await client.setProjectTrust(workspaceId: workspaceId, to: choice)
      answering = false
    }
  }
}
