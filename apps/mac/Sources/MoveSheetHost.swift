import SoyehtClient
import SwiftUI

extension Notification.Name {
  static let moveSoyehtPane = Notification.Name("moveSoyehtPane")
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

  func body(content: Content) -> some View {
    content
      .focusedSceneValue(\.moveOffered, offered)
      .onReceive(NotificationCenter.default.publisher(for: .moveSoyehtPane)) { _ in
        guard agentsPlace, shown == nil, let paneId = client.selectedPaneId,
          let model = MoveSheetEntry.model(for: paneId, in: client)
        else { return }
        shown = (model, client.pane(paneId)?.name ?? "")
      }
      .sheet(
        isPresented: Binding(
          get: { shown != nil },
          set: { if !$0, shown?.model.sheet.canDismiss != false { shown = nil } })
      ) {
        if let shown {
          MoveSheetView(model: shown.model, paneName: shown.paneName) { self.shown = nil }
        }
      }
  }
}
