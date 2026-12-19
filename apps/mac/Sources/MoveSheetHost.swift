import SoyehtClient
import SwiftUI

extension Notification.Name {
  static let moveSoyehtPane = Notification.Name("moveSoyehtPane")
  /// "Bring it back" on the record of a pane; the object is the pane's id.
  static let bringSoyehtPaneBack = Notification.Name("bringSoyehtPaneBack")
}

private struct MoveOfferedKey: FocusedValueKey {
  typealias Value = Bool
}

extension FocusedValues {
  /// Whether the focused pane can be moved to another computer (`MoveSheetEntry`).
  var moveOffered: Bool? {
    get { self[MoveOfferedKey.self] }
    set { self[MoveOfferedKey.self] = newValue }
  }
}

/// Shows "Move to…" as a sheet of the window when the Pane menu asks for it, for the pane that has the
/// focus. There is no sheet while no computer can be moved to: the menu item is not offered then.
struct MoveSheetHost: ViewModifier {
  @Bindable var client: EngineClient
  let agentsPlace: Bool
  @State private var shown: (model: MoveSheetModel, paneName: String)?

  /// Whether "Move to…" is offered for the pane that has the focus: what the Pane menu enables by.
  private var offered: Bool {
    guard agentsPlace, let paneId = client.selectedPaneId, let pane = client.pane(paneId) else {
      return false
    }
    return MoveSheetEntry.offered(
      connected: client.connected, engineOffersMove: client.engineOffers(.session_move),
      mode: pane.mode, computers: client.moveRoute?()?.targets.count ?? 0)
  }

  /// The move of the focused pane that did not finish and that this window can finish.
  private var unfinished: MoveBanner? {
    guard agentsPlace, shown == nil else { return nil }
    return MoveSheetEntry.banner(for: client.selectedPaneId, in: client)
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
      .focusedSceneValue(\.moveOffered, offered)
      .overlay(alignment: .top) {
        if let banner = unfinished {
          MoveUnfinishedBanner(banner: banner) { reopen(banner.move, $0) }
            .padding(.top, DesignTokens.Layout.topBarHeight + MacTheme.Space.x16)
        }
      }
      .onReceive(NotificationCenter.default.publisher(for: .moveSoyehtPane)) { _ in
        guard agentsPlace, shown == nil, let paneId = client.selectedPaneId,
          let model = MoveSheetEntry.model(for: paneId, in: client)
        else { return }
        shown = (model, client.pane(paneId)?.name ?? "")
      }
      .onReceive(NotificationCenter.default.publisher(for: .bringSoyehtPaneBack)) { note in
        guard agentsPlace, shown == nil, let paneId = note.object as? String,
          let card = MoveSheetEntry.record(for: paneId, in: client),
          let model = MoveSheetEntry.bringingBack(card.record, in: client)
        else { return }
        shown = (model, client.pane(paneId)?.name ?? "")
      }
      .sheet(
        isPresented: Binding(
          get: { shown != nil },
          set: { if !$0, shown?.model.canDismiss != false { shown = nil } })
      ) {
        if let shown {
          MoveSheetView(model: shown.model, paneName: shown.paneName) { self.shown = nil }
        }
      }
  }
}
