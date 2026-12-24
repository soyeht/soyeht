import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// The engine writes the person's message when its turn starts, and the pane's update that names the
/// active prompt is what says so: a view that shows the pane reads the message then, not when the
/// turn ends (contract 04, R17).

/// What the engine holds of the agent pane `a`: its transcript and the prompts that wait.
@MainActor private final class Engine {
  var transcript: [TranscriptMessage] = []
  var queue: [PromptItem] = []
  var asked: [RequestMethod] = []
  let client = EngineClient(socket: "/tmp/started-turn/engine.sock")

  init() {
    client.connected = true
    client.upsertPane(pane(active: nil))
    client.agentPanes["a"] = AgentPaneView()
    client.requestStub = { [unowned self] method, _ in
      asked.append(method)
      switch method {
      case .panePrompt:
        queue.append(waiting("p"))
        return try .encoded(PanePromptResult(promptId: "p", queued: true))
      case .paneTranscript:
        return try .encoded(PaneTranscriptResult(items: transcript, nextCursor: nil))
      case .paneQueueList: return try .encoded(PaneQueueListResult(items: queue, draft: false))
      default: throw ClientFailure.invalidFrame
      }
    }
  }

  func pane(active: String?) -> Pane {
    var pane = PaneLayoutFixture.pane("a", workspace: "w", mode: .agent)
    pane.state = active == nil ? .idle : .working
    pane.agent = AgentSession(
      harness: "test-agent", version: "1", fingerprint: "f", options: [], authMethods: [],
      queue: [], draft: false, activePromptId: active, role: .worker)
    return pane
  }

  func waiting(_ id: String) -> PromptItem {
    PromptItem(
      promptId: id, text: "Change the heading", origin: .human, status: .queued,
      queuedAt: "2026-12-24T00:00:00Z")
  }

  /// The turn of the prompt `id` starts: the message enters the transcript and leaves the queue in
  /// the commit that publishes the pane.
  func start(_ id: String, seq: Int) throws {
    transcript.append(
      TranscriptMessage(
        localId: "said-\(id)", generation: 1, seq: "\(seq)", role: .user, kind: .message,
        text: "Change the heading", complete: true, promptId: id,
        attachments: [
          PromptAttachment(kind: .image, name: "element.png", mimeType: "image/png", bytes: "7")
        ]))
    queue = []
    try publish(queued: [])
    try publish(active: id)
  }

  func publish(queued ids: [String]) throws {
    try client.applyAgentEvent(
      .paneQueued,
      .encoded(
        PaneQueuedEvent(
          eventId: "1", at: "2026-12-24T00:00:00Z", paneId: "a", n: UInt32(ids.count),
          promptIds: ids, draft: false)))
  }

  func publish(active: String?) throws {
    try client.applyPaneEvent(.paneUpdated, .object(["pane": .encoded(pane(active: active))]))
  }

  /// The agent's thought at `seq`, as the event that carries it.
  func think(seq: Int) throws {
    try client.applyAgentEvent(
      .paneUpdate,
      .object([
        "eventId": .string("2"), "at": .string("2026-12-24T00:00:01Z"), "paneId": .string("a"),
        "kind": .string("agent_thought_chunk"), "generation": .integer(1),
        "seq": .string("\(seq)"), "localId": .string("thought"), "text": .string("Looking"),
        "complete": .bool(true),
      ]))
  }

  var shown: [String] { client.agentPanes["a"]?.messages.map(\.localId) ?? [] }
  var reads: Int { asked.filter { $0 == .paneTranscript }.count }

  func settled() async {
    for _ in 0..<2000 where !client.readFlights.isIdle {
      try? await Task.sleep(for: .milliseconds(5))
    }
  }
}

@MainActor @Test func aSentPromptThatWaitedIsInTheTranscriptWhenItsTurnStarts() async throws {
  let engine = Engine()
  let viewer = AgentPaneViewer()
  engine.client.agentPaneShown(viewer, "a", true)
  // The prompt is accepted while a configuration change is pending, so it waits; the read that
  // follows the acceptance finds it in the queue and not in the transcript.
  try await engine.client.sendPromptNow("a", text: "Change the heading")
  try engine.publish(queued: ["p"])
  await engine.settled()
  #expect(engine.shown == [])
  #expect(engine.client.agentPanes["a"]?.queue.map(\.promptId) == ["p"], "it is shown as queued")

  try engine.start("p", seq: 5)
  await engine.settled()
  #expect(engine.shown == ["said-p"], "the turn started and has said nothing yet")
  #expect(engine.client.agentPanes["a"]?.messages.first?.attachments?.count == 1)
  #expect(engine.client.agentPanes["a"]?.queue.isEmpty == true)

  try engine.think(seq: 6)
  #expect(engine.shown == ["said-p", "thought"])
  try engine.publish(active: nil)
  engine.client.refreshAgent("a")
  await engine.settled()
  #expect(engine.shown == ["said-p", "thought"], "the read at the end of the turn adds nothing")
}

@MainActor @Test func aPromptAnotherDeviceSentIsInTheTranscriptWhenItsTurnStarts() async throws {
  let engine = Engine()
  let viewer = AgentPaneViewer()
  engine.client.agentPaneShown(viewer, "a", true)
  await engine.settled()

  try engine.start("p", seq: 5)
  await engine.settled()
  #expect(engine.shown == ["said-p"])
}

@MainActor @Test func outputThatArrivesBeforeThePersonsMessageIsPlacedBelowIt() async throws {
  let engine = Engine()
  let viewer = AgentPaneViewer()
  engine.client.agentPaneShown(viewer, "a", true)
  await engine.settled()

  try engine.start("p", seq: 5)
  try engine.think(seq: 6)
  await engine.settled()
  #expect(engine.shown == ["said-p", "thought"])
}

@MainActor @Test func aTurnIsReadOnceWhenItStartsAndNotAtEachUpdateOfThePane() async throws {
  let engine = Engine()
  let viewer = AgentPaneViewer()
  engine.client.agentPaneShown(viewer, "a", true)
  await engine.settled()
  let before = engine.reads

  try engine.start("p", seq: 5)
  await engine.settled()
  for _ in 0..<50 { try engine.publish(active: "p") }
  try engine.publish(queued: [])
  await engine.settled()
  #expect(engine.reads == before + 1)
  try engine.publish(active: nil)
  await engine.settled()
  #expect(engine.reads == before + 1, "a turn that ends is read by its own event")
}

@MainActor @Test func aTurnThatStartsInAPaneNoViewShowsIsReadWhenThePaneIsShown() async throws {
  let engine = Engine()
  try engine.start("p", seq: 5)
  await engine.settled()
  #expect(engine.reads == 0)
  #expect(engine.client.agentPanes.isStale("a"))

  let viewer = AgentPaneViewer()
  engine.client.agentPaneShown(viewer, "a", true)
  await engine.settled()
  #expect(engine.shown == ["said-p"])
}
