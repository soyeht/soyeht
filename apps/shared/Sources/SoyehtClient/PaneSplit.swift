import Foundation
import SoyehtProtocol

/// What a split opens beside a pane.
public enum PaneSplitKind: Equatable, Sendable {
  /// A shell.
  case terminal
  /// An agent of the same harness as the pane (as the desktop does).
  case agent(harness: String)
  /// A web pane of its own, at this address or blank. It is new for every agent rule: nothing of
  /// an agent's use of the pane beside it goes with it.
  case web(url: String?, incognito: Bool)
  /// Neither: the person chooses (a writing pane's companion).
  case chooser
}

/// What the split buttons and keys of a pane header do (the Mac and the desktop alike). A split is
/// tmux's: it opens the new half at once, in the same workspace and the folder the source pane
/// is in, with no chooser in between: a shell beside a shell, an agent of the same harness
/// beside an agent. In a place that shows one kind of pane it opens that kind, never one the place
/// cannot show. Choosing what a pane is stays with the "new pane" action.
public enum PaneSplitPolicy {
  /// What splitting `pane` in `place` opens. The Web place shows web panes alone, so there it is
  /// one, private if `pane` is, at its address unless that is a project's file shown as a page.
  /// Elsewhere a writing pane splits into an agent companion of its document, which needs the
  /// chooser; any other pane that is not an agent opens a shell.
  public static func kind(
    splitting pane: Pane, in place: WorkspaceDestination = .agents
  ) -> PaneSplitKind {
    if place == .web {
      return .web(
        url: pane.projectPath == nil ? pane.url : nil, incognito: pane.incognito == true)
    }
    return switch pane.mode {
    case .writing: .chooser
    case .agent: pane.agent.map { .agent(harness: $0.harness) } ?? .terminal
    case .terminal, .editor, .web: .terminal
    }
  }

  /// The folder the new pane starts in: the source pane's, else its workspace's.
  public static func directory(of anchor: Pane, workspacePath: String?) -> String? {
    if !anchor.cwd.isEmpty { return anchor.cwd }
    return workspacePath.flatMap { $0.isEmpty ? nil : $0 }
  }
}

/// Stands for the pane a split opens until the engine names it.
private let newHalf = "split"

extension EngineClient {
  /// Splits `anchorPaneId`, shown in `place`: the pane `PaneSplitPolicy.kind` says opens beside
  /// it (`axis` horizontal puts it to the right, vertical below), in its workspace and folder, and
  /// takes the focus. The layout is computed from the one stored before the pane existed, the way
  /// the chooser completes a split, so both land the pane in the same place. Returns the new
  /// pane's identifier. A pane that needs the chooser is refused. A shell starts at the size its
  /// half will have in `room`.
  @discardableResult
  public func split(
    _ anchorPaneId: String, axis: PaneLayoutAxis, sizing: PaneLayoutSizingPolicy,
    in place: WorkspaceDestination = .agents, room: NewTerminalRoom? = nil
  ) async throws -> String {
    guard let anchor = panes.first(where: { $0.paneId == anchorPaneId }),
      let workspace = workspaces.first(where: { $0.workspaceId == anchor.workspaceId }),
      let directory = PaneSplitPolicy.directory(of: anchor, workspacePath: workspace.path)
    else { throw ClientFailure.invalidFrame }
    let kind = PaneSplitPolicy.kind(splitting: anchor, in: place)
    guard kind != .chooser else { throw ClientFailure.invalidFrame }
    let base = try paneLayouts.reconciledPresentation(
      for: workspace.workspaceId,
      livePanes: layoutPanes(panes.filter { $0.workspaceId == workspace.workspaceId }),
      sizing: sizing
    ).state.tree
    let slot = PaneLayoutProvisionalInsertion(
      baseTree: base, placeholder: PaneLayoutLeaf(paneId: newHalf, kind: .terminal),
      placement: .split(anchorPaneId: anchorPaneId, axis: axis))
    let paneId: String
    let leafKind: PaneLayoutKind
    switch kind {
    case .agent(let harness):
      paneId = try await createAgentPaneNow(
        directory: directory, harness: harness, model: nil, effort: nil,
        workspaceId: workspace.workspaceId)
      leafKind = .agent
    case .web(let url, let incognito):
      try refuseOnRemote()
      paneId = try await createPaneNow(
        directory: directory, workspaceId: workspace.workspaceId, selecting: true
      ) { workspaceId, _ in
        PaneCreateParams(
          workspaceId: workspaceId, mode: .web, idempotencyKey: UUID().uuidString, url: url,
          incognito: incognito)
      }
      leafKind = .web
    case .terminal, .chooser:
      paneId = try await createTerminalPane(
        directory: directory, workspaceId: workspace.workspaceId, room: room, slot: slot)
      leafKind = .terminal
    }
    let freshState = try paneLayouts.reconciledPresentation(
      for: workspace.workspaceId,
      livePanes: layoutPanes(
        panes.filter { $0.workspaceId == workspace.workspaceId && $0.paneId != paneId }),
      sizing: sizing
    ).state
    let placement: PaneLayoutProvisionalPlacement =
      freshState.tree?.paneIdsInCanonicalOrder.contains(anchorPaneId) == true
      ? slot.placement
      : .arranged(rule: freshState.insertionRule)
    let latestSlot = PaneLayoutProvisionalInsertion(
      baseTree: freshState.tree, placeholder: slot.placeholder, placement: placement)
    try paneLayouts.commit(
      tree: latestSlot.completedTree(
        with: PaneLayoutLeaf(paneId: paneId, kind: leafKind), sizing: sizing),
      workspaceId: workspace.workspaceId)
    return paneId
  }
}
