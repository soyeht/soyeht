import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

// MARK: - contracts/vectors/needs-you.json

private func vector() throws -> JsonValue { try ContractVector.load("needs-you") }

private func unseen(_ value: JsonValue) -> UnseenTurnOutcome? {
  value.string.flatMap(UnseenTurnOutcome.init(rawValue:))
}

private func name(_ item: JsonValue) -> String { item["name"].string ?? "" }

@Test func theShortcutIsTheLetterOfTheSharedVector() throws {
  #expect(String(NeedsYouPolicy.shortcutKey) == (try vector())["shortcut"]["key"].string)
}

@Test func theStatesAndTheirWordsAreTheSharedVectors() throws {
  let vector = try vector()
  for state in NeedsYouState.allCases {
    #expect(state.label == vector["labels"][state.rawValue].string)
  }
  #expect(
    try ContractVector.strings(vector["order"], "order") == NeedsYouState.allCases.map(\.rawValue))
}

@Test func aPaneStateGivesTheStateOfTheSharedVector() throws {
  for item in ContractVector.cases(try vector(), "states") {
    let paneState = try need(PaneState(rawValue: item["paneState"].string ?? ""), name(item))
    #expect(
      NeedsYouPolicy.state(
        of: paneState, hasRequest: item["request"].bool ?? false, unseen: unseen(item["unseen"])
      )
      .rawValue == item["state"].string,
      "\(name(item))")
  }
}

@Test func everyPaneStateHasACaseInTheSharedVector() throws {
  let named = Set(
    ContractVector.cases(try vector(), "states").compactMap { $0["paneState"].string })
  #expect(named == Set(PaneState.allCases.map(\.rawValue)))
}

@Test func aTurnThatEndedLeavesWhatTheSharedVectorSays() throws {
  for item in ContractVector.cases(try vector(), "outcomes") {
    let reason = try need(TurnStopReason(rawValue: item["stopReason"].string ?? ""), "reason")
    #expect(NeedsYouPolicy.unseen(after: reason) == unseen(item["unseen"]), "\(reason)")
  }
}

private func running(_ id: String) -> Pane {
  Pane(
    paneId: id, workspaceId: "w", name: id, cwd: "/tmp", mode: .agent, state: .working,
    source: .protocol, confidence: 1, phrase: "", generation: 1, cols: 80, rows: 24, record: true)
}

@MainActor @Test func theMarksOfAPaneFollowTheSharedVector() throws {
  var viewers: [AgentPaneViewer] = []
  for item in ContractVector.cases(try vector(), "marks") {
    let store = AgentPaneStore()
    for (index, step) in (item["steps"].array ?? []).enumerated() {
      switch step["event"].string {
      case "turn_ended":
        if step["shown"].bool == true {
          viewers.append(AgentPaneViewer())
          _ = store.setViewer(viewers[viewers.count - 1], "p", shown: true)
        }
        let reason = try need(TurnStopReason(rawValue: step["stopReason"].string ?? ""), "reason")
        store.noteTurnEnded("p", stopReason: reason)
        if step["shown"].bool == true, let viewer = viewers.popLast() {
          _ = store.setViewer(viewer, "p", shown: false)
        }
      case "shown":
        viewers.append(AgentPaneViewer())
        _ = store.setViewer(viewers[viewers.count - 1], "p", shown: true)
      default:
        store.noteTurn(of: running("p"))
      }
      #expect(
        store.unseenOutcome(of: "p") == unseen(step["unseen"]), "\(name(item)), step \(index)")
    }
  }
}

@Test func aLineIsMadeAsTheSharedVectorSays() throws {
  for item in ContractVector.cases(try vector(), "summaries") {
    let messages = try (item["messages"].array ?? []).map { message in
      TranscriptMessage(
        localId: UUID().uuidString, generation: 1, seq: "1",
        role: try need(TranscriptRole(rawValue: message["role"].string ?? ""), "role"),
        kind: try need(TranscriptKind(rawValue: message["kind"].string ?? ""), "kind"),
        text: message["text"].string ?? "", complete: true)
    }
    let state = try need(NeedsYouState(rawValue: item["state"].string ?? ""), name(item))
    let source = NeedsYouLineSource(
      requestTitle: item["request"].string, phrase: item["phrase"].string ?? "",
      messages: messages)
    #expect(NeedsYouPolicy.line(of: state, from: source) == item["summary"].string, "\(name(item))")
  }
}

@Test func aLongLineIsCutWithAnEllipsis() throws {
  let limit = ClientPolicy.capsInboxSummaryChars
  let extra = try need((try vector())["clip"]["extra"].int, "extra")
  let cut = NeedsYouPolicy.clipped(String(repeating: "x", count: limit + extra))
  #expect(cut.count == limit && cut.hasSuffix("\u{2026}"))
  #expect(NeedsYouPolicy.clipped(String(repeating: "x", count: limit)).count == limit)
}

@Test func theListIsOrderedFilteredAndSearchedAsTheSharedVectorSays() throws {
  for item in ContractVector.cases(try vector(), "views") {
    let rows = try (item["rows"].array ?? []).map { row in
      NeedsYouRow(
        paneId: row["paneId"].string ?? "", workspaceId: row["workspace"].string ?? "",
        workspaceName: row["workspace"].string ?? "", paneName: row["pane"].string ?? "",
        state: try need(NeedsYouState(rawValue: row["state"].string ?? ""), name(item)),
        summary: row["summary"].string ?? "")
    }
    let filter = try need(NeedsYouFilter(rawValue: item["filter"].string ?? ""), name(item))
    let shown = NeedsYouPolicy.shown(rows, filter: filter, query: item["query"].string ?? "")
    #expect(
      shown.map(\.paneId) == (try ContractVector.strings(item["ids"], "ids")), "\(name(item))")
    #expect(NeedsYouPolicy.needsYouCount(rows) == item["needsYou"].int, "\(name(item))")
  }
}

// MARK: - The client

private func agent(_ id: String, _ workspaceId: String, state: PaneState = .working) -> Pane {
  var pane = running(id)
  pane.workspaceId = workspaceId
  pane.state = state
  return pane
}

@MainActor private func turnEnded(
  _ client: EngineClient, _ paneId: String, _ reason: TurnStopReason
) throws {
  try client.applyAgentEvent(
    .paneTurnEnded,
    .encoded(
      PaneTurnEndedEvent(
        eventId: "1", at: "2026-12-14T00:00:00Z", paneId: paneId, promptId: "prompt",
        stopReason: reason)))
}

@MainActor @Test func aReplyNobodyReadCountsUntilThePaneIsShown() throws {
  let client = EngineClient(socket: "/tmp/sn-needs-you/engine.sock")
  client.connected = true
  client.upsertPane(agent("a", "left"))
  client.upsertPane(agent("b", "right"))
  #expect(client.needsYouCount == 0)

  client.upsertPane(agent("a", "left", state: .idle))
  try turnEnded(client, "a", .end_turn)
  #expect(client.needsYouCount == 1)
  #expect(client.attentionTracker.inboxStates["a"] == .needsYou)
  #expect(client.attentionTracker.inboxStates["b"] == .working)
  #expect(client.agentWaitingTotal == 0, "the app bar's badge counts requests only")

  showPane(client, "a")
  #expect(client.needsYouCount == 0)
  #expect(client.attentionTracker.inboxStates["a"] == .done)
}

@MainActor @Test func aTurnThatEndsInFrontOfThePersonIsRead() throws {
  let client = EngineClient(socket: "/tmp/sn-needs-you-shown/engine.sock")
  client.connected = true
  client.upsertPane(agent("a", "left"))
  showPane(client, "a")
  client.upsertPane(agent("a", "left", state: .idle))
  try turnEnded(client, "a", .end_turn)
  #expect(client.needsYouCount == 0)
  #expect(client.attentionTracker.inboxStates["a"] == .done)
}

@MainActor @Test func theRowsFollowTheWorkspacesAndSayWhatEachPaneAsks() throws {
  var asking = AgentPaneView()
  asking.permission = PermissionRequest(
    requestId: "p", paneId: "b", generation: 1, promptId: "prompt", title: "Run the tests?",
    detail: "", options: [], expiresAt: "later")
  let workspaces = [
    Workspace(workspaceId: "left", name: "Left", path: "/tmp", layout: .object([:])),
    Workspace(workspaceId: "right", name: "Right", path: "/tmp", layout: .object([:])),
  ]
  let panes = [agent("b", "right"), agent("a", "left", state: .idle)]
  let states = AgentAttentionPolicy.summarize(
    panes: panes, attention: { AgentPaneAttention($0 == "b" ? asking : nil) }, unseen: { _ in nil }
  ).inboxStates
  let rows = NeedsYouPolicy.rows(
    workspaces: workspaces, panes: panes, states: states, view: { $0 == "b" ? asking : nil })
  #expect(rows.map(\.paneId) == ["a", "b"])
  #expect(rows.map(\.workspaceName) == ["Left", "Right"])
  #expect(rows.map(\.state) == [.done, .needsYou])
  #expect(rows.map(\.summary) == ["Done", "Run the tests?"])
}
