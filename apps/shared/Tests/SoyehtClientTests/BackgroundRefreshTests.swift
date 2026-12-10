import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

private func agentPane(_ id: String) -> Pane {
  PaneLayoutFixture.pane(id, workspace: "w", mode: .agent)
}

/// The methods an engine was asked.
@MainActor private final class Asked {
  var methods: Set<RequestMethod> = []
}

/// A client that holds one agent pane, `a`, whose engine does not answer: every request times out,
/// as when the machine is too busy to answer in 24 s.
@MainActor private func clientWithASilentEngine(_ asked: Asked) -> EngineClient {
  let client = EngineClient(socket: "/tmp/background-refresh/engine.sock")
  client.connected = true
  client.upsertPane(agentPane("a"))
  client.agentPanes["a"] = AgentPaneView()
  client.requestStub = { method, _ in
    asked.methods.insert(method)
    throw ClientFailure.requestTimeout(method.rawValue)
  }
  return client
}

@MainActor private func settle(_ done: @MainActor () -> Bool) async {
  for _ in 0..<400 where !done() { try? await Task.sleep(for: .milliseconds(5)) }
}

/// A modal over the window takes the keys of the person typing: the Return that was to send a prompt
/// dismisses it. So what nobody asked for never raises one.
@MainActor @Test func aRefreshOfAPaneThatTimesOutRaisesNoAlert() async {
  let asked = Asked()
  let client = clientWithASilentEngine(asked)
  client.refreshAgent("a")
  client.refreshAgentQueue("a")
  client.setDraft("a", active: true)
  await settle { asked.methods.count == 3 }
  #expect(asked.methods == [.paneTranscript, .paneQueueList, .paneDraft])
  // Each request failed with a timeout; give the failures their turn on the main actor.
  for _ in 0..<50 { await Task.yield() }
  #expect(client.problem == nil)
}

/// (One that the engine refuses is still shown: `aBackgroundPaneRequestThatFailsOtherwiseIsStillShown`.)
@MainActor @Test func aRefreshThatFindsTheConnectionLostRaisesNoAlert() async {
  let client = clientWithASilentEngine(Asked())
  client.requestStub = { _, _ in throw ClientFailure.disconnected }
  client.refreshAgentQueue("a")
  for _ in 0..<50 { await Task.yield() }
  #expect(client.problem == nil, "a connection that was lost is the connection's to show")
}

@MainActor @Test func anActionOfThePersonStillRaisesItsAlert() async {
  let client = clientWithASilentEngine(Asked())
  client.perform { throw ClientFailure.requestTimeout("pane.close") }
  await settle { client.problem != nil }
  #expect(client.problem != nil)
}

@MainActor @Test func aPromptQueuedOnAPaneNoViewShowsIsReadWhenThePaneIsShownAndNotBefore()
  async throws
{
  let client = EngineClient(socket: "/tmp/background-refresh/queued.sock")
  client.connected = true
  client.upsertPane(agentPane("a"))
  client.agentPanes["a"] = AgentPaneView()
  var queueReads = 0
  client.requestStub = { method, _ in
    switch method {
    case .paneQueueList:
      queueReads += 1
      return try .encoded(PaneQueueListResult(items: [], draft: false))
    case .paneTranscript: return try .encoded(PaneTranscriptResult(items: [], nextCursor: nil))
    default: throw ClientFailure.invalidFrame
    }
  }
  let queued = PaneQueuedEvent(
    eventId: "1", at: "2026-12-10T00:00:00Z", paneId: "a", n: 1, promptIds: ["p"], draft: false)
  for _ in 0..<20 { try client.applyAgentEvent(.paneQueued, .encoded(queued)) }
  await Task.yield()
  #expect(queueReads == 0, "a pane no view shows does not read its queue at each event")

  let viewer = AgentPaneViewer()
  client.agentPaneShown(viewer, "a", true)
  await settle { queueReads >= 1 }
  #expect(queueReads == 1, "it is read once when a view shows the pane")

  try client.applyAgentEvent(.paneQueued, .encoded(queued))
  await settle { queueReads >= 2 }
  #expect(queueReads == 2, "and at each event while a view shows it")
}
