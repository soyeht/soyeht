import Foundation
import SoyehtProtocol

/// The room a terminal that does not exist yet will be drawn in: the stage of the window, and what
/// the layout and the terminal's cells are measured with. The shell of a new pane starts at the
/// size this gives, so the first thing it writes is written at the width it is shown at.
public struct NewTerminalRoom: Sendable {
  public var stage: PaneLayoutSize
  public var sizing: PaneLayoutSizingPolicy
  public var halo: Double
  /// The cell the terminal view draws, snapped to the pixels of the display as the view does.
  public var cell: PaneLayoutFontMetric
  /// What the terminal view keeps for its scroller, beside the columns.
  public var scrollerWidth: Double
  public var projectPanel: EditorProjectPanelPreference
  /// The window shows only the terminals of the workspace (the Terminal place).
  public var terminalsOnly: Bool

  public init(
    stage: PaneLayoutSize, sizing: PaneLayoutSizingPolicy, halo: Double,
    cell: PaneLayoutFontMetric, scrollerWidth: Double,
    projectPanel: EditorProjectPanelPreference = .automatic, terminalsOnly: Bool = false
  ) {
    self.stage = stage
    self.sizing = sizing
    self.halo = halo
    self.cell = cell
    self.scrollerWidth = scrollerWidth
    self.projectPanel = projectPanel
    self.terminalsOnly = terminalsOnly
  }

  /// The columns and rows of terminal `paneId` once `tree` is on the stage, laid out as the pane
  /// grid lays it out; nil when the stage has no size yet or does not show the pane.
  func grid(of paneId: String, in tree: PaneLayoutTree) throws -> TerminalGrid? {
    guard stage.width > 0, stage.height > 0 else { return nil }
    var shown: PaneLayoutTree? = tree
    if terminalsOnly {
      for leaf in tree.leavesInCanonicalOrder where leaf.kind != .terminal {
        shown = shown?.removingPane(withId: leaf.paneId)
      }
    }
    guard let shown else { return nil }
    let plan = try PaneLayoutFit.layout(
      tree: shown, viewport: stage, sizing: sizing, projectPanel: projectPanel
    ).plan
    return plan.paneRects[paneId].map { grid(inFootprint: $0.size) }
  }

  /// The grid of a terminal alone in its card: the footprint without the halo, the card's inset,
  /// the header and the scroller.
  func grid(inFootprint footprint: PaneLayoutSize) -> TerminalGrid {
    let around = 2 * (halo + PaneLayoutContentMetrics.paneCardInset)
    let header =
      PaneLayoutContentMetrics.genericPaneHeaderHeight + PaneLayoutContentMetrics.paneStackSpacing
    let (width, height) = (footprint.width - around, footprint.height - around - header)
    return TerminalGrid(
      cols: Int((width - scrollerWidth) / cell.characterWidth), rows: Int(height / cell.lineHeight)
    ).clamped
  }
}

/// A pane that is not open yet, for the layout to place among the live ones.
private struct PlacedPane: PaneLayoutSource {
  /// Stands for the new pane; the engine has not named it yet.
  static let new = "new-terminal"

  var paneId: String
  var workspaceId: String
  var mode: PaneMode
  var writingKind: WritingKind?
}

extension NewTerminalRoom {
  /// The size of the view a new terminal of `workspaceId` will have: in the place `slot` holds for
  /// it (a split), else where the arrangement puts a new pane. Nil leaves the engine's default size.
  @MainActor func gridOfNewTerminal(
    in workspaceId: String, of client: EngineClient, slot: PaneLayoutProvisionalInsertion?
  ) -> TerminalGrid? {
    let new = PlacedPane(paneId: PlacedPane.new, workspaceId: workspaceId, mode: .terminal)
    return ClientDiagnostics.attempt("new_terminal_grid_failed", key: workspaceId) {
      let tree: PaneLayoutTree?
      if let slot, slot.fillsSlot {
        tree = try slot.completedTree(with: PaneLayoutLeaf(pane: new), sizing: sizing)
      } else {
        let panes = client.panes.filter { $0.workspaceId == workspaceId }
        let live = client.layoutPanes(panes).map {
          PlacedPane(
            paneId: $0.paneId, workspaceId: $0.workspaceId, mode: $0.mode,
            writingKind: $0.writingKind)
        }
        tree = client.presentedLayoutTree(
          workspaceId: workspaceId, livePanes: live + [new], sizing: sizing)
      }
      return try tree.flatMap { try grid(of: new.paneId, in: $0) }
    } ?? nil
  }
}
