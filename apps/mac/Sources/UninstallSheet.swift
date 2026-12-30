import SoyehtClient
import SoyehtProtocol
import SwiftUI

/// The Mac's surface around "Uninstall Soyeht?" (`UninstallSheetView`), and the menu item that
/// opens it.
private struct UninstallSheetHost: ViewModifier {
  let uninstall: AppUninstall
  let client: EngineClient
  let machines: MachineRegistry

  func body(content: Content) -> some View {
    content.appSheet(
      isPresented: Binding(
        get: { uninstall.isPresented }, set: { if !$0 { uninstall.cancel() } })
    ) {
      MacSheetSurface(kind: .uninstall) { plan in
        UninstallSheetView(
          uninstall: uninstall, openSessions: AppUninstall.openSessions(client.panes),
          heightLimit: plan.heightLimit,
          leaving: { await machines.leavePairedMachines() }
        )
      }
      .background(MacTheme.face)
      .accessibilityElement(children: .contain)
      .accessibilityIdentifier("uninstall-sheet")
    }
  }
}

extension View {
  /// The sheet of "Uninstall Soyeht…", which the app menu opens.
  func uninstallSheet(
    _ uninstall: AppUninstall, client: EngineClient, machines: MachineRegistry
  ) -> some View {
    modifier(UninstallSheetHost(uninstall: uninstall, client: client, machines: machines))
  }
}

/// The app menu's "Uninstall Soyeht…". The sheet hangs on the workspace window, so the item opens
/// that window when the person closed it.
struct UninstallMenuItem: View {
  let uninstall: AppUninstall
  let menu: PaneMenuAvailability
  let window: String
  @Environment(\.openWindow) private var openWindow

  var body: some View {
    WindowCommandItem(menu, ClientPolicy.uninstallMenu, .showsSheet) {
      openWindow(id: window)
      uninstall.ask()
    }
  }
}
