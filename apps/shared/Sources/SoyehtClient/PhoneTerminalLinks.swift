#if os(iOS)
  import Foundation
  import SwiftUI
  import UIKit

  /// Where a link tapped in a phone or iPad terminal, or in an agent's reply, opens. A page the
  /// device cannot reach (an address on the Mac itself) opens in a web pane on the Mac; any other
  /// address opens in the system browser, unless the person asked for web panes
  /// (`WebLinkPreferences`).
  @MainActor struct PhoneTerminalLinks {
    let client: EngineClient
    let preferences = WebLinkPreferences.shared

    func open(_ url: URL, workspaceId: String) {
      switch preferences.destination(for: url.absoluteString) {
      case .soyeht(let target):
        // The terminal stays the selected pane: the web pane is a page on the Mac, and
        // selecting it here would take the terminal's output away.
        Task {
          do {
            _ = try await client.openWeb(
              workspaceId: workspaceId, url: target.absoluteString, select: false)
          } catch { client.tell(error) }
        }
      case .system(let target):
        client.openSystemLink(target) { UIApplication.shared.open($0) }
      case nil:
        client.problem = "Only HTTP and HTTPS links can be opened."
      }
    }
  }

  extension View {
    /// The web addresses of the agents' replies open as those of a terminal do.
    public func opensWebLinks(with client: EngineClient?) -> some View {
      environment(
        \.webLinkOpenAction,
        WebLinkOpenAction { workspaceId, url in
          guard let client else { return }
          PhoneTerminalLinks(client: client).open(url, workspaceId: workspaceId)
        })
    }
  }
#endif
