#if os(macOS)
  import Foundation
  import SoyehtProtocol
  import Testing

  @testable import SoyehtClient

  /// The rendered view of a terminal pane (contract 28) through the real engine: a view that shows a
  /// pane the engine cannot bind to a record is told `unbound` in the engine's own page (which the
  /// merge gate's contract checks hold to the schema), keeps no item, reads again by its beat as
  /// the engine's watch asks, and goes with the view that showed it. A pane's record is bound by
  /// the id Soyeht chose for its harness, which the engine's own runtime test sets in its database
  /// (`tests/runtime/rendered_view.rs`); a plain shell has none.
  @MainActor @Test func aViewOfAShellIsUnboundThroughTheRealEngineAndEndsWhenNoViewShowsIt()
    async throws
  {
    guard let fixture = EngineFixture() else { return }
    let client = EngineClient(socket: fixture.socketPath)
    defer { fixture.tearDown(client) }
    try await fixture.startAndConnect(client)

    let paneId = try await client.createTerminalPane(directory: fixture.directory.path)
    let owner = RenderedViewOwner()
    client.showRenderedView(paneId, owner: owner)
    try await until { client.renderedViews.view(of: paneId).status == .unbound }
    let view = client.renderedViews.view(of: paneId)
    #expect(view.items.isEmpty && !view.readFailed && !view.mayBeIncomplete)
    #expect(client.problem == nil)

    // The cursor of a view with no item is accepted by the engine as it is: the next read answers
    // the same way, not with a reset that would drop what the view holds.
    client.resumeRenderedViews()
    try await Task.sleep(for: .milliseconds(300))
    #expect(client.renderedViews.view(of: paneId).status == .unbound)
    #expect(!client.renderedViews.view(of: paneId).readFailed)

    client.hideRenderedView(paneId, owner: owner)
    #expect(client.renderedViews.view(of: paneId).status == .loading)
    #expect(client.renderedViews.shownPaneIds.isEmpty)
  }
#endif
