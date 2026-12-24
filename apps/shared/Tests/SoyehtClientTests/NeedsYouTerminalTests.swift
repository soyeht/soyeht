import SoyehtProtocol
import SwiftUI
import Testing

@testable import SoyehtClient

// MARK: - The terminal panes of contracts/vectors/needs-you.json (contract 24, section 1.1)

private func cases(_ key: String) throws -> [JsonValue] {
  ContractVector.cases(try ContractVector.load("needs-you"), key)
}

private func unseen(_ value: JsonValue) -> UnseenTurnOutcome? {
  value.string.flatMap(UnseenTurnOutcome.init(rawValue:))
}

/// The pane a case describes: its `mode` (a terminal when left out), its state and whether a known
/// harness runs in it (one does when left out).
private func pane(_ item: JsonValue) throws -> Pane {
  let mode = try need(PaneMode(rawValue: item["mode"].string ?? "terminal"), "mode")
  var pane = PaneLayoutFixture.pane(item["paneId"].string ?? "p", workspace: "w", mode: mode)
  pane.state = try need(PaneState(rawValue: item["paneState"].string ?? ""), "paneState")
  if mode == .terminal, item["harness"].bool ?? true {
    pane.terminalHarness = TerminalHarness(id: "harness", name: "Harness")
  }
  return pane
}

@MainActor private func client(_ panes: [Pane] = []) -> EngineClient {
  let client = EngineClient(socket: "/tmp/sn-needs-you-terminal/engine.sock")
  client.connected = true
  client.upsertWorkspace(
    Workspace(workspaceId: "w", name: "Work", path: "/tmp", layout: .object([:])))
  client.panes = panes
  return client
}

/// Tells the client a change of a pane the way the engine does: the pane, then its state.
@MainActor private func tell(_ client: EngineClient, _ pane: Pane) throws {
  client.upsertPane(pane)
  try client.applyPaneEvent(
    .paneStateChanged,
    .encoded(
      PaneStateChangedEvent(
        eventId: "1", at: "2026-12-23T00:00:00Z", paneId: pane.paneId, state: pane.state,
        confidence: pane.confidence, phrase: pane.phrase, source: pane.source)))
}

@MainActor @Test func aPaneIsListedAsTheSharedVectorSays() throws {
  for item in try cases("panes") {
    let pane = try pane(item)
    let states = AgentAttentionPolicy.summarize(
      panes: [pane], attention: { _ in AgentPaneAttention(nil) },
      unseen: { _ in unseen(item["unseen"]) }
    ).inboxStates
    #expect(states[pane.paneId]?.rawValue == item["state"].string, "\(item["name"].string ?? "")")
  }
}

@MainActor @Test func theMarksOfATerminalFollowTheSharedVector() throws {
  for item in try cases("terminalMarks") {
    let client = client()
    let viewer = AgentPaneViewer()
    for (index, step) in (item["steps"].array ?? []).enumerated() {
      client.agentPaneShown(viewer, "p", step["shown"].bool ?? false)
      switch step["event"].string {
      case "change": try tell(client, pane(step))
      case "snapshot":
        client.panes = [try pane(step)]
        try client.applyAgentSnapshot([:], panes: client.panes)
      default: break
      }
      #expect(
        client.agentPanes.unseenOutcome(of: "p") == unseen(step["unseen"]),
        "\(item["name"].string ?? ""), step \(index)")
    }
  }
}

@MainActor @Test func theBadgesCountAsTheSharedVectorSays() throws {
  for item in try cases("badges") {
    let described = item["panes"].array ?? []
    let client = client(try described.map(pane))
    for one in described where one["request"].bool == true {
      let paneId = try need(one["paneId"].string, "paneId")
      client.agentPanes.update(paneId) {
        $0.permission = PermissionRequest(
          requestId: "r", paneId: paneId, generation: 1, promptId: "prompt", title: "Run it?",
          detail: "", options: [], expiresAt: "later")
      }
    }
    #expect(client.needsYouCount == item["needsYou"].int)
    #expect(client.agentWaitingTotal == item["requests"].int)
    #expect(client.agentAttentionRequests.count == item["requests"].int, "notifications too")
  }
}

// MARK: - The client

private func terminal(_ id: String, _ state: PaneState, _ phrase: String) throws -> Pane {
  var pane = try pane(
    .object(["paneId": .string(id), "paneState": .string(state.rawValue)]))
  pane.phrase = phrase
  return pane
}

@MainActor @Test func theRowOfATerminalSaysTheEnginesPhraseInThePlaceOfItsPane() throws {
  let client = client([
    try terminal("t", .waiting_for_you, "Asks for permission"),
    agentPane("a", workspaceId: "w", state: .waiting_for_you),
    PaneLayoutFixture.pane("shell", workspace: "w", mode: .terminal),
  ])
  let rows = NeedsYouPolicy.shown(client.needsYouRows(), filter: .needsYou, query: "")
  #expect(rows.map(\.paneId) == ["t", "a"], "in the order of the panes, not agents first")
  #expect(rows.first?.summary == "Asks for permission")
  #expect(rows.first?.workspaceName == "Work")
  #expect(!client.agentWorking && client.agentAttention(in: "w") == .none)
}

@MainActor @Test func aPaneThatClosedWhileTheClientWasAwayLeavesNoMark() throws {
  let client = client([try terminal("t", .working, "Working")])
  try tell(client, terminal("t", .idle, "Waits at its prompt"))
  #expect(client.needsYouCount == 1)
  client.panes = []
  try client.applyAgentSnapshot([:], panes: [])
  #expect(client.agentPanes.unseenOutcome(of: "t") == nil)
  #expect(client.needsYouCount == 0)
}

#if os(macOS)
  import AppKit

  /// A pane as the Mac's grid holds it: a card that is drawn, one that stays mounted in a tab
  /// nobody has open, or none at all.
  private struct Card: View {
    enum Place { case drawn, inClosedTab, unmounted }
    let client: EngineClient
    var paneId = "t"
    let place: Place

    var body: some View {
      if place != .unmounted {
        Color.clear.modifier(
          PaneShownReport(client: client, paneId: paneId, isVisible: place == .drawn))
      }
    }
  }

  /// What the Mac's window does with the card in each situation of the vector: the grid of another
  /// workspace, place or machine takes its place, a zoom draws the zoomed pane alone, and a window
  /// that is behind or minimised keeps its views.
  private func place(in situation: String) throws -> Card.Place {
    switch situation {
    case "in_view", "zoomed", "window_behind", "window_minimised": return .drawn
    case "tab_not_open": return .inClosedTab
    case "other_workspace", "place_without_panes", "place_of_other_panes", "another_pane_zoomed",
      "other_machine":
      return .unmounted
    default: return try need(nil, situation)
    }
  }

  @MainActor private func settle(_ host: NSView) async throws {
    host.layoutSubtreeIfNeeded()
    try await Task.sleep(for: .milliseconds(50))
  }

  @MainActor @Test func aViewShowsAPaneWhenTheSharedVectorSays() async throws {
    for item in try cases("inView") {
      let situation = try need(item["situation"].string, "situation")
      let client = client([
        try terminal("t", .working, "Working"), agentPane("a", workspaceId: "w", state: .working),
      ])
      let hosts = ["t", "a"].map { paneId in
        NSHostingView(rootView: Card(client: client, paneId: paneId, place: .drawn))
      }
      for host in hosts { try await settle(host) }
      for host in hosts {
        host.rootView = Card(
          client: client, paneId: host.rootView.paneId, place: try place(in: situation))
        try await settle(host)
      }
      try tell(client, terminal("t", .idle, "Waits at its prompt"))
      client.upsertPane(agentPane("a", workspaceId: "w", state: .idle))
      client.agentPanes.noteTurnEnded("a", stopReason: .end_turn)
      #expect(client.needsYouCount == (item["seen"].bool == true ? 0 : 2), "\(situation)")
    }
  }

  @MainActor @Test func aMountedTerminalReadsItsReplyOnlyWhileItIsOnScreen() async throws {
    let client = client([try terminal("t", .working, "Working")])
    let host = NSHostingView(rootView: Card(client: client, place: .inClosedTab))
    try await settle(host)
    try tell(client, terminal("t", .idle, "Waits at its prompt"))
    #expect(client.needsYouCount == 1, "a hidden terminal is not shown because it is mounted")

    host.rootView = Card(client: client, place: .drawn)
    try await settle(host)
    #expect(client.needsYouCount == 0)
    try tell(client, terminal("t", .working, "Working"))
    try tell(client, terminal("t", .idle, "Waits at its prompt"))
    #expect(client.needsYouCount == 0, "the person is looking at it")

    host.rootView = Card(client: client, place: .inClosedTab)
    try await settle(host)
    try tell(client, terminal("t", .working, "Working"))
    try tell(client, terminal("t", .idle, "Waits at its prompt"))
    #expect(client.needsYouCount == 1)
  }
#endif
