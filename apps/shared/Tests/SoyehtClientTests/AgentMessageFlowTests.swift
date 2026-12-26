import Foundation
import Observation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// The `pane.queued` event of a vector case; `at` is the moment it was published.
private func queuedEvent(_ event: JsonValue, at: String = "2026-12-14T10:00:00Z") throws
  -> PaneQueuedEvent
{
  var sender: AgentMessageSource?
  if case .object = event["agentMessage"] {
    sender = try event["agentMessage"].decoded(AgentMessageSource.self)
  }
  return PaneQueuedEvent(
    eventId: "1", at: at, paneId: try need(event["paneId"].string, "paneId"), n: 1, promptIds: [],
    draft: false, agentMessage: sender, paneName: event["paneName"].string)
}

private func clock(_ text: String) throws -> Date {
  try need(UsageTimestamp.date(from: text), "a time")
}

@Test func theChipsOfAMessageAreTheSharedVector() throws {
  let vector = try ContractVector.load("agent-message-flow")
  for entry in ContractVector.cases(vector, "ends") {
    let name = entry["name"].string ?? "?"
    let ends = AgentMessageFlowPresentation.ends(of: try queuedEvent(entry["event"]))
    if entry["none"].bool == true {
      #expect(ends == nil, "\(name)")
      continue
    }
    #expect(ends?.sender.paneId == entry["sender"]["paneId"].string, "\(name)")
    #expect(ends?.sender.text == entry["sender"]["text"].string, "\(name)")
    #expect(ends?.receiver.paneId == entry["receiver"]["paneId"].string, "\(name)")
    #expect(ends?.receiver.text == entry["receiver"]["text"].string, "\(name)")
  }
}

@Test func anEventIsNewsOnlyWhileTheChipsStay() throws {
  let vector = try ContractVector.load("agent-message-flow")
  for entry in ContractVector.cases(vector, "freshness") {
    let current = AgentMessageFlowPresentation.isCurrent(
      at: try need(entry["at"].string, "at"), now: try clock(try need(entry["now"].string, "now")),
      hold: ClientPolicy.messageFlowSeconds)
    #expect(current == entry["current"].bool, "\(entry["name"].string ?? "?")")
  }
}

/// The holds of a store's chips, which end when the test says and in the order they began.
@MainActor private final class Holds {
  private(set) var asked: [Duration] = []
  private(set) var ended = 0
  private var waiting: [CheckedContinuation<Void, Never>] = []

  func wait(_ duration: Duration) async {
    asked.append(duration)
    await withCheckedContinuation { waiting.append($0) }
    // The store's own step after its wait runs in this same turn of the main actor.
    ended += 1
  }

  /// Ends the oldest `count` holds, and returns once the store has acted on them.
  /// This relies on the store's step after its wait running with no suspension after `ended += 1`:
  /// with a hop there, what a test expects right after `end` would race.
  func end(_ count: Int) async throws {
    let target = ended + count
    for _ in 0..<count { waiting.removeFirst().resume() }
    try await waitUntil { self.ended == target }
  }
}

/// A store that shows the message of the vector from `pane-a` to `pane-b`, and that message.
@MainActor private func shown(wait: @escaping @MainActor (Duration) async throws -> Void) throws
  -> (AgentMessageFlowStore, PaneQueuedEvent)
{
  let now = try clock("2026-12-14T10:00:00Z")
  let store = AgentMessageFlowStore(now: { now }, wait: wait)
  let vector = try ContractVector.load("agent-message-flow")
  let event = try queuedEvent(ContractVector.cases(vector, "ends")[0]["event"])
  store.note(event)
  return (store, event)
}

@MainActor
@Test func aMessageLightsBothPanesAndEachFlowEndsOnItsOwn() async throws {
  let holds = Holds()
  let (store, first) = try shown { await holds.wait($0) }
  #expect(store.flow(for: "pane-a")?.text == "→ Builder")
  #expect(store.flow(for: "pane-a")?.direction == .sent)
  #expect(store.flow(for: "pane-b")?.text == "← Planner")
  #expect(store.flow(for: "pane-b")?.direction == .received)
  #expect(store.flow(for: "pane-c") == nil)

  // A second message before the first ends: the first one's end does not clear the newer chip.
  try await waitUntil { holds.asked.count == 2 }
  store.note(first)
  try #require(await settle { holds.asked.count == 4 })
  try await holds.end(2)
  #expect(store.flow(for: "pane-a") != nil)
  #expect(store.flow(for: "pane-b") != nil)
  try await holds.end(2)
  #expect(store.flow(for: "pane-a") == nil)
  #expect(store.flow(for: "pane-b") == nil)
  // Every chip asked for the hold of the contract.
  let hold = Duration.seconds(ClientPolicy.messageFlowSeconds)
  #expect(holds.asked == Array(repeating: hold, count: 4))
}

@MainActor
@Test func aReplayedMessageShowsNothing() throws {
  let store = AgentMessageFlowStore(
    hold: .seconds(1), now: { (try? clock("2026-12-14T10:00:00Z")) ?? .now })
  let vector = try ContractVector.load("agent-message-flow")
  let old = try queuedEvent(
    ContractVector.cases(vector, "ends")[0]["event"], at: "2026-12-14T09:00:00Z")
  store.note(old)
  #expect(store.flow(for: "pane-a") == nil)
  #expect(store.flow(for: "pane-b") == nil)
}

@MainActor
@Test func forgetAndRemoveAllClearObservedCellsBeforeDroppingThem() throws {
  let (store, _) = try shown { _ in throw CancellationError() }

  for (paneId, drop) in [
    ("pane-a", { store.forget("pane-a") }), ("pane-b", { store.removeAll() }),
  ] {
    nonisolated(unsafe) var told = false
    withObservationTracking {
      #expect(store.flow(for: paneId) != nil)
    } onChange: {
      told = true
    }
    drop()
    #expect(told)
    #expect(store.flow(for: paneId) == nil)
  }
}
