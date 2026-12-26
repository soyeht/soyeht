import SoyehtClient
import SwiftUI

extension Notification.Name {
  static let moveSoyehtPane = Notification.Name("moveSoyehtPane")
  /// The button of the record of a pane, "Bring it back" or "Release it here anyway"; the object is
  /// the pane's id.
  static let answerSoyehtMoveRecord = Notification.Name("answerSoyehtMoveRecord")
}

/// Shows "Move to…" as a sheet of the window when the Pane menu asks for it, for the pane that has the
/// focus. There is no sheet while no computer can be moved to: the menu item is dimmed then and says why.
struct MoveSheetHost: ViewModifier {
  @Bindable var client: EngineClient
  let agentsPlace: Bool
  @State private var shown: (model: MoveSheetModel, paneName: String)?
  @State private var owner = UUID()
  @Environment(PaneMenuAvailability.self) private var menu

  /// "Move to…" for the pane that has the focus: what the Pane menu shows.
  private var entry: MoveMenuEntry? {
    guard agentsPlace, let paneId = client.selectedPaneId else { return nil }
    return MoveSheetEntry.menu(for: paneId, in: client)
  }

  /// The move of the focused pane that did not finish.
  private var unfinished: MoveBanner? {
    guard agentsPlace, shown == nil else { return nil }
    return MoveSheetEntry.banner(for: client.selectedPaneId, in: client)
  }

  /// Closes the sheet and remembers its choices if an open move was paused, so Finish from the
  /// banner keeps them.
  private func close() {
    if let model = shown?.model { MoveSheetEntry.remember(model.sheet, in: client) }
    shown = nil
  }

  /// Finish or cancel `move`: the sheet opens on it and does what was asked.
  private func reopen(_ move: UnfinishedMove, _ action: MoveAction) {
    guard shown == nil, let paneId = move.paneId,
      let model = MoveSheetEntry.reopening(move, doing: action, in: client)
    else { return }
    shown = (model, client.pane(paneId)?.name ?? "")
  }

  func body(content: Content) -> some View {
    content
      .onChange(of: entry, initial: true) { _, entry in menu.reportMove(entry, by: owner) }
      .onDisappear { menu.moveReportEnded(by: owner) }
      .overlay(alignment: .top) {
        if let banner = unfinished {
          MoveUnfinishedBanner(banner: banner) { reopen(banner.move, $0) }
            .coversPanes("unfinished-move")
            .padding(.top, DesignTokens.Layout.topBarHeight + MacTheme.Space.x16)
        }
      }
      .onReceive(NotificationCenter.default.publisher(for: .moveSoyehtPane)) { _ in
        guard menu.isEnabled, shown == nil, let paneId = client.selectedPaneId,
          let model = MoveSheetEntry.model(for: paneId, in: client)
        else { return }
        shown = (model, client.pane(paneId)?.name ?? "")
      }
      .onReceive(NotificationCenter.default.publisher(for: .answerSoyehtMoveRecord)) { note in
        guard agentsPlace, shown == nil, let paneId = note.object as? String,
          let card = MoveSheetEntry.record(for: paneId, in: client),
          let model = MoveSheetEntry.answering(card, in: client)
        else { return }
        shown = (model, client.pane(paneId)?.name ?? "")
      }
      .appSheet(
        isPresented: Binding(
          get: { shown != nil },
          set: { if !$0, shown?.model.sheet.canDismiss != false { close() } })
      ) {
        if let shown {
          MoveSheetView(model: shown.model, paneName: shown.paneName) { close() }
        }
      }
  }
}
