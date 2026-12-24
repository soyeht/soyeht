import Foundation
import SoyehtProtocol

/// The question a person is asked before something closes, with the word on its button.
public struct CloseConfirmation: Equatable, Sendable {
  public let title: String
  public let message: String
  public let confirmTitle: String
  /// Whether agreeing loses something: a running program ends, or unsaved text is gone.
  public let isDestructive: Bool

  public init(
    title: String, message: String, confirmTitle: String = "Close", isDestructive: Bool = true
  ) {
    self.title = title
    self.message = message
    self.confirmTitle = confirmTitle
    self.isDestructive = isDestructive
  }

  /// The question for a pane that runs a process: a terminal, an agent or a web page.
  public static let runningPane = CloseConfirmation(
    title: "Close pane?", message: "The process in this pane will be terminated.")
}

/// What a close that waits for the person's answer is now. The question is read from the replica,
/// so it can go by itself: the pane is closed from elsewhere, or a document's save lands.
public enum PendingClose: Equatable, Sendable {
  /// The question still stands.
  case asking(CloseConfirmation)
  /// Nothing is left to ask: the close the person asked for happens.
  case close
  /// What was to close is gone, or can no longer be judged: the request is dropped.
  case drop

  public var question: CloseConfirmation? {
    if case .asking(let question) = self { question } else { nil }
  }

  /// Applies it to `id`, what waits for the answer. A question that still stands keeps the id;
  /// otherwise the id is cleared, and `close` runs when the close is still to happen. A Cancel
  /// pressed as a save lands can lose to this: what closes then has nothing left to lose.
  public func settle(_ id: inout String?, close: (String) -> Void) {
    guard question == nil, let target = id else { return }
    id = nil
    if self == .close { close(target) }
  }
}

/// When closing a pane or a workspace asks first. The Mac and the paired iPhone and iPad share
/// it, so both answer the same way.
public enum PaneClosePolicy {
  /// The word on the button that closes a workspace.
  public static let closeWorkspaceTitle = "Close workspace"

  /// The question to ask before closing `pane`, or `nil` when it closes at once. A pane that
  /// runs a process always asks. A document asks only while it holds unsaved changes, and an
  /// editor tab only when its draft conflicts with the disk. `file` is the pane's open file.
  public static func confirmation(for pane: Pane, file: FileDocument?) -> CloseConfirmation? {
    switch pane.mode {
    case .terminal, .agent, .web:
      return .runningPane
    case .writing:
      let name = fileName(file, fallback: pane.name)
      switch WritingChromePolicy().closeDisposition(fileName: name, dirty: file?.dirty == true) {
      case .closeImmediately: return nil
      case .confirm(let title, let message):
        return CloseConfirmation(title: title, message: message)
      }
    case .editor:
      guard EditorTabPolicy.closeNeedsConfirmation(file) else { return nil }
      return CloseConfirmation(
        title: "Close \(fileName(file, fallback: pane.name))?",
        message: "Its changes conflict with the file on disk. The draft stays on the computer.",
        isDestructive: false)
    }
  }

  /// The question to ask before closing a workspace, or `nil` when it holds no pane. Closing a
  /// workspace closes every pane in it, so it asks whenever there is one, whether or not
  /// anything runs there; its folder and files are not touched. This is the question for a
  /// person's own close (the tab's button); the engine's `workspace.close` itself never asks,
  /// so a close a script or an agent sends does not wait on a dialog.
  public static func confirmation(for workspace: Workspace, paneCount: Int) -> CloseConfirmation? {
    guard paneCount > 0 else { return nil }
    let panes = paneCount == 1 ? "its pane" : "its \(paneCount) panes"
    return CloseConfirmation(
      title: "Close \(workspace.name)?",
      message: "The processes in \(panes) will be terminated. The folder stays on the computer.",
      confirmTitle: closeWorkspaceTitle)
  }

  private static func fileName(_ file: FileDocument?, fallback: String) -> String {
    file.map { WorkspaceFolderPolicy.name(of: $0.path) } ?? fallback
  }
}

extension EngineClient {
  /// The question to ask before closing the pane, or `nil` when it closes at once.
  public func closeConfirmation(forPane paneId: String) -> CloseConfirmation? {
    guard let pane = panes.first(where: { $0.paneId == paneId }) else { return nil }
    return PaneClosePolicy.confirmation(
      for: pane, file: editorFiles.values.first { $0.file.paneId == paneId }?.file)
  }

  /// The question to ask before closing the workspace, or `nil` when it closes at once.
  public func closeConfirmation(forWorkspace workspaceId: String) -> CloseConfirmation? {
    guard let workspace = workspaces.first(where: { $0.workspaceId == workspaceId }) else {
      return nil
    }
    return PaneClosePolicy.confirmation(
      for: workspace, paneCount: panes.filter { $0.workspaceId == workspaceId }.count)
  }

  /// What the close of the pane that waits for its answer is now.
  public func pendingClose(forPane paneId: String) -> PendingClose {
    if let question = closeConfirmation(forPane: paneId) { return .asking(question) }
    // Only a document stops asking while its pane is there, and only its file can say that it
    // has nothing left to lose: without the file the pane stays. The next press closes it with
    // no question, and nothing typed is lost by that: the engine keeps a closed pane's draft
    // with its file (`prepare_pane_close` only marks the pane closed), and opening the path
    // again brings it back (`reconcile_reopened_file`).
    let judged =
      panes.contains { $0.paneId == paneId }
      && editorFiles.values.contains { $0.file.paneId == paneId }
    return judged ? .close : .drop
  }

  /// What the close of the workspace that waits for its answer is now. It stops asking when it
  /// is gone or empty, and neither is closed on an old press: an empty one loses nothing by
  /// staying, and the engine, which publishes each `pane.closed` before `workspace.closed`, may
  /// have closed it already.
  public func pendingClose(forWorkspace workspaceId: String) -> PendingClose {
    closeConfirmation(forWorkspace: workspaceId).map(PendingClose.asking) ?? .drop
  }

  /// Closes a workspace and its panes, after what was typed in its documents has reached the
  /// engine, as `closePaneSavingEdits` does for one pane. When the engine refuses, the
  /// workspace stays and the person is told so. One that another client or a script closed first
  /// is closed as asked, and nothing is said. Returns whether it is closed.
  @discardableResult
  public func closeWorkspaceReportingFailure(_ workspaceId: String) async -> Bool {
    for editor in editorFiles.values where editor.file.workspaceId == workspaceId {
      await flushEditorEdits(fileId: editor.file.fileId)
    }
    do {
      try await closeWorkspace(workspaceId)
      return true
    } catch {
      if Self.isNotFound(error) { return true }
      problem = "Couldn't close the workspace. It is still available."
      return false
    }
  }

  /// Closes a pane the way its kind needs: an editor tab hands its place to the next tab, and a
  /// document saves what the person typed first. When the engine refuses an edit the pane closes
  /// all the same: the replica has dropped the unsent edits, reported `problem` and read the
  /// file again, so a pane kept open would show text the engine never took (the Mac's text view
  /// can still hold the typed characters, but they no longer match the file), and a second
  /// close would lose them just as well. Returns once the engine has answered: false when the pane
  /// is still there, refused or out of reach, and `problem` says why. `stalled` hears before that of
  /// a try that did not get through.
  @discardableResult
  public func closePaneSavingEdits(_ paneId: String, stalled: () -> Void = {}) async
    -> Bool
  {
    guard let pane = panes.first(where: { $0.paneId == paneId }) else { return true }
    do {
      switch pane.mode {
      case .editor:
        try await closeEditorTab(paneId, stalled: stalled)
      case .writing:
        if let fileId = editorFiles.values.first(where: { $0.file.paneId == paneId })?.file.fileId {
          await flushEditorEdits(fileId: fileId)
        }
        try await closePane(paneId, stalled: stalled)
      case .terminal, .agent, .web:
        try await closePane(paneId, stalled: stalled)
      }
      return true
    } catch {
      if absorbMissingPane(paneId, error) { return true }
      problem = error.localizedDescription
      return false
    }
  }
}
