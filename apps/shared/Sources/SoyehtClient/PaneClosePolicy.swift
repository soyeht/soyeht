import Foundation
import SoyehtProtocol

/// The question a person is asked before something closes, with the word on its button.
public struct CloseConfirmation: Equatable, Sendable {
  public let title: String
  public let message: String
  public let confirmTitle: String
  /// Whether agreeing loses something: a running program ends, or unsaved text is gone.
  public let isDestructive: Bool
  /// The files the question says lose what was typed in them. An answer covers no other file: one
  /// whose edits are refused while the person reads the question is not in it.
  let losingEditsIn: Set<String>

  init(
    title: String, message: String, confirmTitle: String = "Close", isDestructive: Bool = true,
    losingEditsIn: Set<String> = []
  ) {
    self.title = title
    self.message = message
    self.confirmTitle = confirmTitle
    self.isDestructive = isDestructive
    self.losingEditsIn = losingEditsIn
  }

  /// The question for a pane that runs a process: a terminal, an agent or a web page.
  public static func runningPane(named name: String) -> CloseConfirmation {
    let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
    let subject = trimmed.isEmpty ? "pane" : trimmed
    return CloseConfirmation(
      title: "Close \(subject)?", message: "The process in this pane will be terminated.")
  }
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
      return .runningPane(named: pane.name)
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
    let file = editorFiles.values.first { $0.file.paneId == paneId }?.file
    if let file, closingLosesEdits(file.fileId) {
      return CloseConfirmation(
        title: "Close \(WorkspaceFolderPolicy.name(of: file.path))?",
        message: ClientPolicy.editorEditsLostOnClose, losingEditsIn: [file.fileId])
    }
    return PaneClosePolicy.confirmation(for: pane, file: file)
  }

  /// The question to ask before closing the workspace, or `nil` when it closes at once.
  public func closeConfirmation(forWorkspace workspaceId: String) -> CloseConfirmation? {
    guard let workspace = workspaces.first(where: { $0.workspaceId == workspaceId }) else {
      return nil
    }
    let question = PaneClosePolicy.confirmation(
      for: workspace, paneCount: panes.filter { $0.workspaceId == workspaceId }.count)
    let losing = editorFiles.values.map(\.file).filter {
      $0.workspaceId == workspaceId && closingLosesEdits($0.fileId)
    }
    guard let question, !losing.isEmpty else { return question }
    let names = losing.map { WorkspaceFolderPolicy.name(of: $0.path) }.sorted()
      .joined(separator: ", ")
    return CloseConfirmation(
      title: question.title,
      message: "\(names): \(ClientPolicy.editorEditsLostOnClose) \(question.message)",
      confirmTitle: question.confirmTitle, losingEditsIn: Set(losing.map(\.fileId)))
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
  /// engine, as `closePaneSavingEdits` does for one pane. When the engine refuses, or typed text
  /// is still only here, the workspace stays and the person is told so. One that another client or
  /// a script closed first is closed as asked, and nothing is said. A person who typed in the
  /// workspace meanwhile has gone on, so it is not closed. `question` is the one the person
  /// answered, if one was asked. Returns whether it is closed.
  @discardableResult
  public func closeWorkspaceReportingFailure(
    _ workspaceId: String, answered question: CloseConfirmation? = nil
  ) async -> Bool {
    let typed = typedInWorkspace[workspaceId]
    do {
      // Every file is tried, so that the question of the next close names all that stay.
      var stopped: (any Error)?
      for file in filesWithUnsentEdits where file.workspaceId == workspaceId {
        do { try await settleEditorWritesBeforeClosing(file.fileId, answered: question) } catch {
          stopped = stopped ?? error
        }
      }
      guard typedInWorkspace[workspaceId] == typed else {
        forgetCloseAnswer(question)
        return false
      }
      if let stopped { throw stopped }
      try await closeWorkspace(workspaceId)
      return true
    } catch {
      forgetCloseAnswer(question)
      if Self.isNotFound(error) { return true }
      if case ClientFailure.editorCommand = error {
        tell(error)
      } else {
        problem = "Couldn't close the workspace. It is still available."
      }
      return false
    }
  }

  /// Closes a pane the way its kind needs: an editor tab hands its place to the next tab, and a
  /// document saves what the person typed first. A pane whose edits are still only here stays, and
  /// the person is told why: without a connection until there is one, and in an editor pane whose
  /// edits the engine refuses until they answer `question` (`closeConfirmation`), the one that was
  /// on screen and says so. A writing pane closes when the engine refuses an edit: the replica has
  /// dropped it, reported `problem` and read the file again, so a second close would lose it just as
  /// well. Returns once the engine has answered: false when the pane is still there, refused or out
  /// of reach, and `problem` says why. `stalled` hears before that of a try that did not get through.
  @discardableResult
  public func closePaneSavingEdits(
    _ paneId: String, answered question: CloseConfirmation? = nil, stalled: () -> Void = {}
  ) async -> Bool {
    guard let pane = panes.first(where: { $0.paneId == paneId }) else { return true }
    do {
      switch pane.mode {
      case .editor:
        try await closeEditorTab(paneId, answered: question, stalled: stalled)
      case .writing:
        if let fileId = editorFiles.values.first(where: { $0.file.paneId == paneId })?.file.fileId {
          try await settleEditorWritesBeforeClosing(fileId, answered: question)
        }
        try await closePane(paneId, stalled: stalled)
      case .terminal, .agent, .web:
        try await closePane(paneId, stalled: stalled)
      }
      return true
    } catch {
      forgetCloseAnswer(question)
      if absorbMissingPane(paneId, error) { return true }
      tell(error)
      return false
    }
  }
}
