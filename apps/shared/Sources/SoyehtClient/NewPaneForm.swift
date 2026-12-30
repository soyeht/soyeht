import Foundation
import SoyehtProtocol

/// What a new pane runs: a shell, an agent, or a new writing document.
public enum NewPaneKind: Equatable, Sendable {
  case terminal
  case agent
  case writing(WritingSection)

  public init(mode: PaneMode) {
    self = mode == .agent ? .agent : .terminal
  }

  /// Whether the form's message field takes the keyboard back when a popover of the form (the
  /// agent choice) closes. Closing a popover leaves nothing focused, and the window then hands
  /// the keyboard to its first focusable control, a workspace tab, so the next typed text would
  /// land in a pane instead of the message. Only an agent form has a message field.
  public var returnsFocusToPromptAfterPopover: Bool { self == .agent }
}

/// The first line of the new-pane form's message: its text, and at the trailing edge the hint
/// that names the shortcut to it. They never overlap: the text stops short of the hint's room,
/// and a field too narrow for both gives the hint up before anything else of the form.
public enum NewPanePromptLayout {
  /// The width the text leaves free for the hint in a field this wide, or nil when the hint is
  /// not drawn and the text takes the whole line.
  public static func shortcutHintRoom(fieldWidth: Double) -> Double? {
    let room = PaneLayoutContentMetrics.newPanePromptTrailingInset
    return fieldWidth - room >= PaneLayoutContentMetrics.newPaneHintTextWidth ? room : nil
  }
}

/// Why the "create" button of the new-pane form is off. One rule for every client, so the
/// Mac sheet and the iPhone and iPad sheet agree on what they accept.
public enum NewPaneBlocker: Equatable, Sendable {
  case noFolder
  case noAgent
  case agentUnavailable
  case terminalHarnessUnavailable
  case promptTooLong
  case noTitle

  public var explanation: String {
    switch self {
    case .noFolder: "Choose a folder on the computer."
    case .noAgent: "Choose an agent."
    case .agentUnavailable: "This agent is not ready. Choose another or check it again."
    case .terminalHarnessUnavailable:
      "This harness cannot start in a terminal on that computer. Choose another or a plain shell."
    case .promptTooLong: "The first message is too long."
    case .noTitle: "Give the document a title."
    }
  }
}

/// The choices behind the new-pane sheet: where it runs, what it runs, for a terminal which
/// harness if any, and for an agent which harness, model, effort and permission mode. The sheet
/// edits it; the shared client creates the pane from it.
public struct NewPaneForm: Equatable, Sendable {
  public var kind: NewPaneKind
  /// Absolute path of the folder on the Mac. The pane's workspace is the one at this path,
  /// unless `workspaceId` names it.
  public var directory = ""
  /// The workspace the pane joins, when the form fills a slot of that workspace's layout (a
  /// split). The folder is then only the pane's working directory, so another folder, or another
  /// spelling of the workspace's own, never makes a new workspace.
  public var workspaceId: String?
  /// The harness a terminal pane starts with its hooks; empty, the default, is a plain shell.
  /// It is not the agent's `harness`, so changing the kind of pane carries neither choice over.
  public var terminalHarness = ""
  public var harness = ""
  /// Empty means the harness default.
  public var model = ""
  /// Empty means the harness default.
  public var effort = ""
  /// `nil` lets the engine apply the harness's preferred mode.
  public var permissionMode: String?
  /// The agent's first message; blank sends nothing.
  public var prompt = ""
  /// The new document's title, for a writing pane.
  public var title = ""

  public init(kind: NewPaneKind = .agent, directory: String = "", workspaceId: String? = nil) {
    self.kind = kind
    self.directory = directory
    self.workspaceId = workspaceId
  }

  /// Choosing another harness drops the model, effort and mode of the previous one.
  public mutating func chooseHarness(_ id: String) {
    guard id != harness else { return }
    harness = id
    model = ""
    effort = ""
    permissionMode = nil
  }

  /// Keeps the chosen harness while it is available; otherwise takes the preferred one or the
  /// most recently ready one. Does nothing while no harness can run.
  public mutating func keepOrChooseHarness(in harnesses: [HarnessInfo], preferredId: String?) {
    if harnesses.first(where: { $0.id == harness })?.available == true { return }
    guard
      let first = HarnessPickerModel.defaultHarness(in: harnesses, preferredId: preferredId)
    else { return }
    chooseHarness(first.id)
  }

  /// The chosen agent when it can run, else `nil`. Watching this loads its options when the
  /// choice changes and when an already-chosen agent becomes available.
  public func availableHarness(in harnesses: [HarnessInfo]) -> String? {
    !harness.isEmpty && harnesses.first(where: { $0.id == harness })?.available == true
      ? harness : nil
  }

  public var firstPrompt: String { prompt.trimmingCharacters(in: .whitespacesAndNewlines) }

  /// What stops the pane from being created, or `nil` when it can be.
  public func blocker(harnesses: [HarnessInfo], submitting: Bool = false) -> NewPaneBlocker? {
    if directory.isEmpty { return .noFolder }
    switch kind {
    case .terminal:
      // A chosen harness that went away blocks: the person asked for it, not for a shell.
      return terminalHarness.isEmpty
        || TerminalHarnessModel.offered(harnesses).contains { $0.id == terminalHarness }
        ? nil : .terminalHarnessUnavailable
    case .agent:
      guard !harness.isEmpty else { return .noAgent }
      guard harnesses.first(where: { $0.id == harness })?.available == true else {
        return .agentUnavailable
      }
      return firstPrompt.utf8.count > ProtocolLimits.promptBytes ? .promptTooLong : nil
    case .writing:
      return WritingDocumentDraft(title: title).submission(creating: submitting) == nil
        ? .noTitle : nil
    }
  }

  public func canCreate(harnesses: [HarnessInfo], submitting: Bool = false) -> Bool {
    !submitting && blocker(harnesses: harnesses) == nil
  }

  public static let creatingText = "Creating…"
  /// Switches the Mac new-pane form between terminal and agent.
  public static let modeSwitchShortcut = EditorShortcut(key: "m", shift: true)

  /// What the form says while it cannot create the pane, or `nil` when it can: Return and the send
  /// button answer with these words, never with nothing.
  public func refusal(
    harnesses: [HarnessInfo], engineAnswers: Bool, choosesFolders: Bool,
    submitting: Bool = false
  ) -> String? {
    if submitting { return Self.creatingText }
    guard engineAnswers else { return PaneMenuAvailability.waitsForEngine }
    guard let blocker = blocker(harnesses: harnesses) else { return nil }
    return blocker == .noFolder && !choosesFolders
      ? ClientPolicy.machineFolderNotChoosable : blocker.explanation
  }

  /// The line a terminal form shows: what it opens, or why the chosen harness cannot.
  public func terminalNote(harnesses: [HarnessInfo]) -> String {
    let blocked = blocker(harnesses: harnesses)
    if let blocked, blocked == .terminalHarnessUnavailable { return blocked.explanation }
    return TerminalHarnessModel.summary(harnesses, chosen: terminalHarness)
  }

  /// The agent chip's text: the chosen model, else the harness, else a prompt to choose.
  public func agentLabel(harnesses: [HarnessInfo], catalogue: AgentCatalogue?) -> String {
    catalogue?.models.first { $0.id == model }?.name
      ?? harnesses.first { $0.id == harness }?.name ?? "Choose agent"
  }
}

extension EngineClient {
  /// Creates the pane the form describes in its folder's workspace, opening that workspace
  /// when the Mac has none for the folder yet. Returns the new pane's identifier. The agent's
  /// first message is not sent here: the caller sends `form.firstPrompt` once the pane shows.
  ///
  /// `room` is where the pane will be drawn and `slot` the place a split holds for it: a terminal
  /// starts at the size it will have there (`NewTerminalRoom`).
  public func createPane(
    _ form: NewPaneForm, room: NewTerminalRoom? = nil, slot: PaneLayoutProvisionalInsertion? = nil
  ) async throws -> String {
    // A path of the engine's machine, sent back as it is: read as a path of this computer, a
    // Windows one would be taken for a relative one (contract 22, section 7).
    let directory = form.directory
    switch form.kind {
    case .terminal:
      return try await createTerminalPane(
        directory: directory, workspaceId: form.workspaceId,
        harness: form.terminalHarness.isEmpty ? nil : form.terminalHarness, room: room, slot: slot)
    case .agent:
      return try await createAgentPaneNow(
        directory: directory, harness: form.harness,
        model: form.model.isEmpty ? nil : form.model,
        effort: form.effort.isEmpty ? nil : form.effort,
        permissionMode: form.permissionMode, workspaceId: form.workspaceId)
    case .writing(let section):
      guard
        let submission = WritingDocumentDraft(title: form.title).submission(creating: false)
      else { throw ClientFailure.invalidFrame }
      let workspace = try await paneWorkspaceId(pinned: form.workspaceId, directory: directory)
      return try await createWritingDocument(
        workspaceId: workspace, section: section, title: submission.title
      ).pane.paneId
    }
  }
}

extension EngineClient {
  /// Starts a terminal in `directory`: a shell, or `harness` with its hooks (contract 28). The
  /// pane joins `workspaceId` when one is given (a split's placeholder is a slot of that
  /// workspace's layout), else the workspace at the folder. The program starts at the size of the
  /// view it will have in `room`: one started at another size writes its first lines for that one,
  /// and the history keeps them.
  public func createTerminalPane(
    directory: String, workspaceId pinned: String? = nil, harness: String? = nil,
    room: NewTerminalRoom? = nil, slot: PaneLayoutProvisionalInsertion? = nil
  ) async throws -> String {
    try await createPaneNow(directory: directory, workspaceId: pinned, selecting: true) {
      workspaceId, path in
      let grid = room?.gridOfNewTerminal(in: workspaceId, of: self, slot: slot)
      // The engine names a harness's pane after the harness.
      return PaneCreateParams(
        workspaceId: workspaceId, mode: .terminal, cwd: path,
        name: harness == nil ? "Terminal" : nil,
        cols: grid.map { UInt32($0.cols) }, rows: grid.map { UInt32($0.rows) },
        idempotencyKey: UUID().uuidString, harness: harness)
    }
  }

  /// The workspace a new pane joins: the one it was asked for, else the one rooted at its folder
  /// (made when the Mac has none). The folder is a spelling of a path and never decides which
  /// workspace a pane that was asked for one joins.
  func paneWorkspaceId(pinned: String?, directory: String) async throws -> String {
    if let pinned { return pinned }
    return try await createWorkspace(path: directory).workspaceId
  }

  /// Makes the pane `params` describes in `paneWorkspaceId`'s workspace.
  func createPaneNow(
    directory: String, workspaceId pinned: String?, selecting: Bool,
    params: (_ workspaceId: String, _ cwd: String) -> PaneCreateParams
  ) async throws -> String {
    let asked = shownWorkspaceId
    let workspaceId = try await paneWorkspaceId(pinned: pinned, directory: directory)
    let result = try await mutation(.paneCreate, params(workspaceId, directory))
    let paneId = try result.decoded(PaneCreateResult.self).paneId
    if selecting { selectAnswered(paneId, in: workspaceId, askedFrom: asked) }
    return paneId
  }
}
