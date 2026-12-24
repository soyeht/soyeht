#if os(macOS)
  import AppKit
  import SoyehtProtocol
  import SwiftUI
  import Testing

  @testable import SoyehtClient

  /// The panes of the workspace on screen beside each other. Those of another one are not drawn.
  private struct ShownWorkspace: View {
    let client: EngineClient

    var body: some View {
      HStack {
        ForEach(client.panes(in: client.shownWorkspaceId ?? ""), id: \.paneId) { pane in
          Group {
            if pane.mode == .terminal {
              MacTerminal(client: client, paneId: pane.paneId)
            } else {
              PaneText(paneId: pane.paneId, keeper: nil, writing: pane.mode == .writing)
            }
          }
          .paneKeyboard(of: pane.paneId, in: client)
        }
      }
    }
  }

  @MainActor private func views<Found: NSView>(_: Found.Type, in view: NSView) -> [Found] {
    (view as? Found).map { [$0] } ?? view.subviews.flatMap { views(Found.self, in: $0) }
  }

  /// The person leaves a workspace from a text that stands beside a terminal, its first pane, and
  /// comes back by the workspace's tab. The next keys are the text's, with no click: a terminal
  /// could run them.
  @MainActor @Test(arguments: [PaneMode.writing, .editor])
  func aWorkspaceComesBackWithTheKeyboardInTheTextItWasLeftAt(mode: PaneMode) async throws {
    PaneInteriorRendering.registerFonts()
    _ = NSApplication.shared
    let client = EngineClient(socket: "/tmp/sn-render-only/engine.sock")
    for id in ["here", "there"] {
      client.upsertWorkspace(
        Workspace(workspaceId: id, name: id, path: "/repo", layout: .object([:])))
    }
    client.upsertPane(PaneLayoutFixture.pane("shell", workspace: "here", mode: .terminal))
    client.upsertPane(PaneLayoutFixture.pane("text", workspace: "here", mode: mode))
    client.upsertPane(PaneLayoutFixture.pane("other", workspace: "there", mode: .terminal))
    client.selectWorkspace("here")
    client.select("text")
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 800, height: 400), styleMask: [.titled],
      backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    defer { window.close() }
    let host = NSHostingView(rootView: ShownWorkspace(client: client))
    window.contentView = host
    host.layoutSubtreeIfNeeded()
    try await waitUntil { window.firstResponder is HostFileTextView }

    client.selectWorkspace("there")
    host.layoutSubtreeIfNeeded()
    try await waitUntil {
      views(HostFileTextView.self, in: host).isEmpty && window.firstResponder is TerminalSurface
    }
    client.selectWorkspace("here")
    host.layoutSubtreeIfNeeded()
    try await waitUntil {
      views(HostFileTextView.self, in: host).count == 1
        && views(TerminalSurface.self, in: host).count == 1
    }
    for _ in 0..<5 { await Task.yield() }

    let text = try #require(views(HostFileTextView.self, in: host).first)
    let shell = try #require(views(TerminalSurface.self, in: host).first)
    #expect(window.firstResponder === text)
    #expect(!shell.takesKeys)
    try window.type("k")
    #expect(text.string.contains("k"))
  }
#endif
