import Foundation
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

/// The waits of the chips, each one released by the test, so no assertion depends on how long the
/// host takes to run a timer.
@MainActor private final class HeldSleeps {
  private var waiting: [CheckedContinuation<Void, Never>] = []
  private(set) var returned = 0

  var started: Int { waiting.count }

  func sleep(_ hold: Duration) async {
    await withCheckedContinuation { waiting.append($0) }
    returned += 1
  }

  /// Ends the waits from `first` up to, not including, `end`, and returns once each has run on.
  func release(from first: Int, to end: Int) async {
    let before = returned
    for index in first..<end { waiting[index].resume() }
    await settle { returned == before + (end - first) }
    await Task.yield()
  }
}

@MainActor
@Test func aMessageLightsBothPanesAndEachFlowEndsOnItsOwn() async throws {
  let sleeps = HeldSleeps()
  let store = AgentMessageFlowStore(
    hold: .seconds(1), now: { (try? clock("2026-12-14T10:00:00Z")) ?? .now },
    sleep: { await sleeps.sleep($0) })
  let vector = try ContractVector.load("agent-message-flow")
  let first = try queuedEvent(ContractVector.cases(vector, "ends")[0]["event"])
  store.note(first)
  #expect(store.flow(for: "pane-a")?.text == "→ Builder")
  #expect(store.flow(for: "pane-a")?.direction == .sent)
  #expect(store.flow(for: "pane-b")?.text == "← Planner")
  #expect(store.flow(for: "pane-b")?.direction == .received)
  #expect(store.flow(for: "pane-c") == nil)
  await settle { sleeps.started == 2 }

  // A second message before the first ends: the first one's end does not clear the newer chip.
  store.note(first)
  await settle { sleeps.started == 4 }
  await sleeps.release(from: 0, to: 2)
  #expect(store.flow(for: "pane-a") != nil)
  #expect(store.flow(for: "pane-b") != nil)
  await sleeps.release(from: 2, to: 4)
  #expect(store.flow(for: "pane-a") == nil)
  #expect(store.flow(for: "pane-b") == nil)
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
