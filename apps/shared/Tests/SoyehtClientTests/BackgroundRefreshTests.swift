import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// A modal over the window takes the keys of the person typing: the Return that was to send a prompt
/// dismisses it. So what nobody asked for (a refresh, a beat, a hydration, the sources of the "/"
/// list, a terminal's subscription) never raises one for a failure of the connection, and still
/// raises one for any other (`settleUnrequested`). A test that says nothing was raised waits for
/// the failure to be settled first (`quietFailures`), never for a number of turns.

private func pane(_ id: String, _ mode: PaneMode = .agent) -> Pane {
  PaneLayoutFixture.pane(id, workspace: "w", mode: mode)
}

/// The methods an engine was asked.
@MainActor private final class Asked {
  var methods: [RequestMethod] = []
}

/// A client that holds the panes `a` (an agent) and `t` (a terminal), whose engine answers
/// `answer` to every request, and records what it was asked.
@MainActor private func engine(
  _ asked: Asked, answer: @escaping @MainActor (RequestMethod) throws -> JsonValue
)
  -> EngineClient
{
  let client = EngineClient(socket: "/tmp/background-refresh/engine.sock")
  client.connected = true
  client.upsertPane(pane("a"))
  client.agentPanes["a"] = AgentPaneView()
  client.requestStub = { method, _ in
    asked.methods.append(method)
    return try answer(method)
  }
  return client
}

private let timesOut: @MainActor (RequestMethod) throws -> JsonValue = {
  throw ClientFailure.requestTimeout($0.rawValue)
}

private let refused: @MainActor (RequestMethod) throws -> JsonValue = { _ in
  throw ClientFailure.remote("internal_error", "Engine failed")
}

@MainActor private func settle(_ done: @MainActor () -> Bool) async {
  for _ in 0..<2000 where !done() { try? await Task.sleep(for: .milliseconds(5)) }
}

@MainActor @Test func aRefreshOfAPaneThatTimesOutRaisesNoAlert() async {
  let asked = Asked()
  let client = engine(asked, answer: timesOut)
  client.refreshAgent("a")
  client.refreshAgentQueue("a")
  client.setDraft("a", active: true)
  await settle { client.quietFailures == 3 }
  #expect(client.quietFailures == 3)
  #expect(Set(asked.methods) == [.paneTranscript, .paneQueueList, .paneDraft])
  #expect(client.problem == nil)
}

@MainActor @Test func aRefreshThatFindsTheConnectionLostRaisesNoAlert() async {
  let client = engine(Asked()) { _ in throw ClientFailure.disconnected }
  client.refreshAgentQueue("a")
  await settle { client.quietFailures == 1 }
  #expect(client.quietFailures == 1)
  #expect(client.problem == nil, "a connection that was lost is the connection's to show")
}

@MainActor @Test func theHydrationOfAShownPaneThatTimesOutRaisesNoAlertAndOneThatIsRefusedDoes()
  async
{
  let client = engine(Asked(), answer: timesOut)
  await client.hydratePresentedAgentPanes([PresentedPane(paneId: "a", isVisible: true)])
  #expect(client.quietFailures == 1)
  #expect(client.problem == nil)

  let refusing = engine(Asked(), answer: refused)
  await refusing.hydratePresentedAgentPanes([PresentedPane(paneId: "a", isVisible: true)])
  #expect(refusing.problem == "Engine failed")
  #expect(refusing.quietFailures == 0)
}

@MainActor @Test func theSlashSourcesOfAComposerThatTimeOutRaiseNoAlert() async {
  // The skills fail.
  let skills = engine(Asked(), answer: timesOut)
  await skills.loadSlashSources(paneId: "a")
  #expect(skills.quietFailures == 1)
  #expect(skills.problem == nil)
  // The skills load and the commands fail.
  let commands = engine(Asked()) { method in
    if method == .skillsList {
      return try .encoded(SkillsListResult(items: [], userDirectory: "/skills"))
    }
    throw ClientFailure.requestTimeout(method.rawValue)
  }
  await commands.loadSlashSources(paneId: "a")
  #expect(commands.quietFailures == 1)
  #expect(commands.problem == nil)
}

@MainActor @Test func theSlashSourcesOfAComposerThatTheEngineRefusesStillRaiseTheAlert() async {
  let skills = engine(Asked(), answer: refused)
  await skills.loadSlashSources(paneId: "a")
  #expect(skills.problem == "Engine failed")
  let commands = engine(Asked()) { method in
    if method == .skillsList {
      return try .encoded(SkillsListResult(items: [], userDirectory: "/skills"))
    }
    throw ClientFailure.remote("internal_error", "Commands failed")
  }
  await commands.loadSlashSources(paneId: "a")
  #expect(commands.problem == "Commands failed")
  #expect(skills.quietFailures == 0 && commands.quietFailures == 0)
}

#if os(macOS)
  @MainActor @Test func theSubscriptionOfATerminalThatArrivesRaisesNoAlertWhenItTimesOut()
    async
  {
    let asked = Asked()
    let client = engine(asked, answer: timesOut)
    client.acceptPane(pane("t", .terminal))
    await settle { client.quietFailures == 1 }
    #expect(asked.methods == [.paneStreamSubscribe])
    #expect(client.quietFailures == 1)
    #expect(client.problem == nil)

    let refusing = engine(Asked(), answer: refused)
    refusing.acceptPane(pane("t", .terminal))
    await settle { refusing.problem != nil }
    #expect(refusing.problem == "Engine failed", "a subscription the engine refuses is shown")
  }
#endif

/// What a person asks for still raises its alert.
@MainActor @Test func anActionOfThePersonStillRaisesItsAlert() async {
  let client = engine(Asked(), answer: timesOut)
  client.perform { throw ClientFailure.requestTimeout("pane.close") }
  await settle { client.problem != nil }
  #expect(client.problem == "The engine did not respond to pane.close in time.")
  #expect(client.quietFailures == 0)
}

@MainActor @Test func aPromptQueuedOnAPaneNoViewShowsIsReadWhenThePaneIsShownAndNotBefore()
  async throws
{
  var queueReads = 0
  let client = engine(Asked()) { method in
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
  #expect(client.agentPanes.isStale("a"), "the pane waits to be read")
  #expect(queueReads == 0, "a pane no view shows does not read its queue at each event")

  let viewer = AgentPaneViewer()
  client.agentPaneShown(viewer, "a", true)
  await settle { queueReads >= 1 }
  #expect(queueReads == 1, "it is read once when a view shows the pane")
  await settle { !client.agentPanes.isStale("a") }
  #expect(!client.agentPanes.isStale("a"))

  try client.applyAgentEvent(.paneQueued, .encoded(queued))
  await settle { queueReads >= 2 }
  #expect(queueReads == 2, "and at each event while a view shows it")
}

@MainActor @Test func aPaneWhoseQueueReadFailedIsStillReadTheNextTimeItIsShown() async {
  var failing = true
  let client = engine(Asked()) { method in
    switch method {
    case .paneTranscript: return try .encoded(PaneTranscriptResult(items: [], nextCursor: nil))
    case .paneQueueList:
      if failing { throw ClientFailure.requestTimeout(method.rawValue) }
      return try .encoded(PaneQueueListResult(items: [], draft: false))
    default: throw ClientFailure.invalidFrame
    }
  }
  client.agentPanes.markStale("a")
  let viewer = AgentPaneViewer()
  client.agentPaneShown(viewer, "a", true)
  await settle { client.quietFailures == 1 }
  #expect(client.agentPanes.isStale("a"), "the queue was not read: the pane stays stale")
  failing = false
  client.agentPaneShown(viewer, "a", false)
  client.agentPaneShown(viewer, "a", true)
  await settle { !client.agentPanes.isStale("a") }
  #expect(!client.agentPanes.isStale("a"))
}
