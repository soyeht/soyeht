#if os(macOS)
  import AppKit
  import SoyehtProtocol
  import SwiftUI
  import Testing

  @testable import SoyehtClient

  private typealias Fixture = RenderedViewFixture

  private func asked(truncated: Bool = false) -> RenderedItem {
    var item = Fixture.item("ask-1", seq: 3, kind: .permission_request, text: nil)
    item.tool = ToolCall(
      toolCallId: "ask-1", title: "rm -rf build", kind: "Bash", status: .pending, locations: [])
    item.options = [PermissionOption(optionId: "1", kind: .allow_once, name: "Yes")]
    item.truncated = truncated ? true : nil
    return item
  }

  /// The conversation of a terminal pane and the card of a question render in the palette in the
  /// light and dark themes. With `SOYEHT_DESIGN_SHOTS_DIR` set, each render is written there.
  @MainActor @Test(arguments: [TerminalColorTheme.neoMilk, .neoDeepHarbor])
  func aTerminalPanesConversationRendersInThePalette(theme: TerminalColorTheme) async throws {
    PaneInteriorRendering.registerFonts()
    let palette = theme.palette
    let style = AgentConversationStyle.pane(SoyehtThemeColorSet(palette: palette))
    let client = EngineClient(socket: "/tmp/sn-rendered-shot/engine.sock")
    client.connected = true
    client.renderedViews.beatInterval = .seconds(3600)
    var pane = PaneLayoutFixture.pane("p", workspace: "w", mode: .terminal)
    pane.terminalHarness = TerminalHarness(id: "registry.claude-acp", name: "Claude")
    client.upsertPane(pane)
    var said = Fixture.item("u", seq: 1, kind: .user_message, text: "Clean the build")
    said.truncated = true
    let items = [said, Fixture.call("make", seq: 2, status: .completed), asked()]
    client.requestStub = { _, _ in try .encoded(Fixture.page(items: items)) }
    let owner = RenderedViewOwner()
    client.showRenderedView("p", owner: owner)
    await settle { client.renderedViews.isCurrent("p") }

    let conversation = RenderedConversationView(
      client: client, paneId: "p", style: style, openTerminal: {})
    let size = CGSize(width: 393, height: 700)
    let pixels = try PaneInteriorRendering.shot(
      "terminal-conversation", AnyView(conversation), size: size, theme: theme)
    #expect(PaneInteriorRendering.share(of: palette.face, in: pixels) > 0.1, "\(theme)")

    // A question shown whole offers its answers; one that was cut offers none and says why.
    for (name, truncated) in [("question", false), ("question-cut", true)] {
      let card = RenderedQuestionCard(
        question: try #require(RenderedQuestion(asked(truncated: truncated))), answer: nil,
        style: style, choose: { _ in }, openTerminal: {}
      )
      .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
      .background(style.face)
      let drawn = try PaneInteriorRendering.shot(
        name, AnyView(card), size: CGSize(width: 393, height: 260), theme: theme)
      #expect(PaneInteriorRendering.share(of: palette.face, in: drawn) > 0.1, "\(theme) \(name)")
    }
    client.hideRenderedView("p", owner: owner)
  }
#endif
