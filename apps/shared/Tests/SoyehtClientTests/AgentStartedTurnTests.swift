import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// From the moment the engine accepts a prompt until its turn ends the person's message is on screen
/// once: in the waiting list, then in the transcript. The engine writes its row when the turn
/// starts, and the pane's update that names the active prompt is what says so (contract 04, R17).

/// What the engine holds of the agent pane `a`: its transcript and the prompts that wait.
@MainActor private final class Engine {
  var transcript: [TranscriptMessage] = []
  var queue: [PromptItem] = []
  var asked: [RequestMethod] = []
  /// While it is set, a read of the transcript is answered later with what it held when asked.
  var holdsTranscript = false
  var refusesTranscript = false
  private var held: [CheckedContinuation<Void, Never>] = []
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
        if refusesTranscript { throw ClientFailure.disconnected }
        let page = PaneTranscriptResult(items: transcript, nextCursor: nil)
        if holdsTranscript { await withCheckedContinuation { held.append($0) } }
        return try .encoded(page)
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

  /// The reads of the transcript that were held are answered.
  func answer() {
    holdsTranscript = false
    let waiting = held
    held = []
    for one in waiting { one.resume() }
  }

  /// The prompt waits, and the client that shows the pane lists it.
  func accept(_ id: String) async throws {
    queue = [waiting(id)]
    try publish(queued: [id])
    await settled()
  }

  func publish(queued ids: [String], draft: Bool = false) throws {
    try client.applyAgentEvent(
      .paneQueued,
      .encoded(
        PaneQueuedEvent(
          eventId: "1", at: "2026-12-24T00:00:00Z", paneId: "a", n: UInt32(ids.count),
          promptIds: ids, draft: draft)))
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
  var queued: [String] { client.agentPanes["a"]?.queue.map(\.promptId) ?? [] }
  var reads: Int { asked.filter { $0 == .paneTranscript }.count }

  /// Until `done`, for a state that is reached while a read is still held.
  func until(_ done: () -> Bool) async {
    for _ in 0..<2000 where !done() { try? await Task.sleep(for: .milliseconds(5)) }
  }

  func settled() async {
    for _ in 0..<2000 where !client.readFlights.isIdle {
      try? await Task.sleep(for: .milliseconds(5))
    }
  }
}

/// An engine whose pane `a` a view shows; the view lives as long as the pair does.
@MainActor private func shownPane() async -> (engine: Engine, viewer: AgentPaneViewer) {
  let engine = Engine()
  let viewer = AgentPaneViewer()
  engine.client.agentPaneShown(viewer, "a", true)
  await engine.settled()
  return (engine, viewer)
}

@MainActor @Test func aPromptThatWaitedIsInTheTranscriptWhenItsTurnStarts() async throws {
  let (engine, viewer) = await shownPane()
  // The prompt is accepted while a configuration change is pending, so it waits; the read that
  // follows the acceptance finds it in the queue and not in the transcript.
  try await engine.client.sendPromptNow("a", text: "Change the heading")
  try engine.publish(queued: ["p"])
  await engine.settled()
  #expect(engine.shown == [] && engine.queued == ["p"])

  try engine.start("p", seq: 5)
  await engine.settled()
  #expect(engine.shown == ["said-p"], "the turn started and has said nothing yet")
  #expect(engine.client.agentPanes["a"]?.messages.first?.attachments?.count == 1)
  #expect(engine.queued == [])

  try engine.think(seq: 6)
  try engine.publish(active: nil)
  engine.client.refreshAgent("a")
  await engine.settled()
  #expect(engine.shown == ["said-p", "thought"], "the read at the end of the turn adds nothing")
  withExtendedLifetime(viewer) {}
}

@MainActor @Test func aMessageToAnIdlePaneIsOnScreenDuringTheWholeWaitForTheFirstOutput()
  async throws
{
  let (engine, viewer) = await shownPane()
  try await engine.client.sendPromptNow("a", text: "Change the heading")
  #expect(engine.queued == ["p"])
  try engine.start("p", seq: 5)
  // The agent has said nothing yet: only updates of the pane arrive, none with output.
  await engine.until {
    engine.shown.count + engine.queued.count != 1 || engine.client.readFlights.isIdle
  }
  for _ in 0..<20 {
    #expect(engine.shown == ["said-p"] && engine.queued == [])
    try engine.publish(active: "p")
    await engine.settled()
  }
  try engine.think(seq: 6)
  #expect(engine.shown == ["said-p", "thought"])
  withExtendedLifetime(viewer) {}
}

@MainActor @Test func aPromptAnotherDeviceSentIsInTheTranscriptWhenItsTurnStarts() async throws {
  let (engine, viewer) = await shownPane()
  try engine.start("p", seq: 5)
  await engine.settled()
  #expect(engine.shown == ["said-p"])
  withExtendedLifetime(viewer) {}
}

@MainActor @Test func aPromptStaysInTheWaitingListUntilItsRowIsDrawn() async throws {
  let (engine, viewer) = await shownPane()
  try await engine.accept("p")
  #expect(engine.queued == ["p"])

  let asked = engine.asked.count
  engine.holdsTranscript = true
  try engine.start("p", seq: 5)
  // The queue was read and no longer lists the prompt; its row is still on its way.
  await engine.until { engine.asked.dropFirst(asked).contains(.paneTranscript) }
  #expect(engine.shown == [] && engine.queued == ["p"], "never in neither")
  engine.answer()
  await engine.settled()
  #expect(engine.shown == ["said-p"] && engine.queued == [], "never in both")
  withExtendedLifetime(viewer) {}
}

@MainActor @Test func aPromptThatStartsBetweenTheTwoReadsIsNotShownTwice() async throws {
  let (engine, viewer) = await shownPane()
  try await engine.accept("p")
  try engine.start("p", seq: 5)
  // The queue as it was read just before the turn started.
  engine.queue = [engine.waiting("p")]
  await engine.settled()
  #expect(engine.shown == ["said-p"] && engine.queued == [])
  withExtendedLifetime(viewer) {}
}

@MainActor @Test func aHiddenPaneIsReadOnceWhenItIsShownHoweverManyUpdatesArrived() async throws {
  let engine = Engine()
  try engine.start("p", seq: 5)
  for _ in 0..<50 { try engine.publish(active: "p") }
  await engine.settled()
  #expect(engine.reads == 0)
  #expect(engine.client.agentPanes.isStale("a"))

  let viewer = AgentPaneViewer()
  engine.client.agentPaneShown(viewer, "a", true)
  await engine.settled()
  #expect(engine.reads == 1)
  #expect(engine.shown == ["said-p"])
  withExtendedLifetime(viewer) {}
}

@MainActor @Test func aDraftBeatAndAnUpdateOfTheSameTurnReadNoTranscript() async throws {
  let (engine, viewer) = await shownPane()
  try engine.start("p", seq: 5)
  await engine.settled()
  let before = engine.reads
  for _ in 0..<50 {
    try engine.publish(queued: [], draft: true)
    try engine.publish(active: "p")
  }
  await engine.settled()
  #expect(engine.reads == before)
  withExtendedLifetime(viewer) {}
}

@MainActor @Test func outputThatArrivesDuringTheReadIsBelowTheMessageAndNothingIsTwice()
  async throws
{
  let (engine, viewer) = await shownPane()
  engine.holdsTranscript = true
  try engine.start("p", seq: 5)
  await engine.until { engine.asked.last == .paneTranscript }
  try engine.think(seq: 6)
  #expect(engine.shown == ["thought"])
  engine.answer()
  await engine.settled()
  #expect(engine.shown == ["said-p", "thought"])
  engine.client.refreshAgent("a")
  await engine.settled()
  #expect(engine.shown == ["said-p", "thought"])
  withExtendedLifetime(viewer) {}
}

@MainActor @Test func aReadTheLostConnectionEndedIsMadeAgainOnReconnectAndRaisesNoAlert()
  async throws
{
  let (engine, viewer) = await shownPane()
  engine.refusesTranscript = true
  try engine.start("p", seq: 5)
  await engine.settled()
  #expect(engine.shown == [])
  #expect(engine.client.agentPanes.isStale("a"))
  #expect(engine.client.problem == nil)

  engine.refusesTranscript = false
  engine.client.resetAgentSession()
  await engine.client.hydratePresentedAgentPanes([PresentedPane(paneId: "a", isVisible: true)])
  #expect(engine.shown == ["said-p"])
  #expect(!engine.client.agentPanes.isStale("a"))
  #expect(engine.client.problem == nil)
  withExtendedLifetime(viewer) {}
}
