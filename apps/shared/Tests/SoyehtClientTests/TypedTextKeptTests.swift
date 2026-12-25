import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

@MainActor @Test func elicitationAnswersComeBackForTheSameRequestAndNotForAnother() {
  let drafts = AgentPromptDrafts()
  drafts.setElicitationValue("Alice", for: "p1", requestId: "r1", key: "name")
  drafts.setElicitationValue("first", for: "p1", requestId: "r1", key: "note")
  #expect(
    drafts.elicitationValues(for: "p1", requestId: "r1") == ["name": "Alice", "note": "first"])
  #expect(drafts.elicitationValues(for: "p1", requestId: "r2").isEmpty)

  drafts.setElicitationValue("Bob", for: "p1", requestId: "r2", key: "name")
  #expect(drafts.elicitationValues(for: "p1", requestId: "r2") == ["name": "Bob"])
  #expect(drafts.elicitationValues(for: "p1", requestId: "r1").isEmpty)
}

@MainActor @Test func aClosedPanesElicitationAnswersAreForgotten() throws {
  let client = EngineClient(socket: "/tmp/typed-text-kept.sock")
  client.drafts = AgentPromptDrafts()
  let pane = PaneLayoutFixture.pane("p1", workspace: "work", mode: .agent)
  try client.applyPaneCreated(
    PaneCreatedEvent(eventId: "1", at: "2026-11-10T12:00:00Z", pane: pane))
  client.drafts.setElicitationValue("yes", for: "p1", requestId: "r1", key: "ok")

  try client.applyPaneEvent(.paneClosed, .object(["paneId": .string("p1")]))

  #expect(client.drafts.elicitationValues(for: "p1", requestId: "r1").isEmpty)
}

@MainActor @Test func retainOnlyDropsElicitationAnswersWithoutWritingThemToDisk() throws {
  let folder = try makeDraftFolder()
  // ignored: temporary test folder cleanup does not affect the test result
  defer { try? FileManager.default.removeItem(at: folder) }
  let drafts = AgentPromptDrafts()
  drafts.keep(in: folder)
  drafts.setElicitationValue("keep", for: "alive", requestId: "r1", key: "a")
  drafts.setElicitationValue("drop", for: "gone", requestId: "r1", key: "a")

  drafts.retainOnly(["alive"])
  drafts.flush()

  #expect(drafts.elicitationValues(for: "alive", requestId: "r1") == ["a": "keep"])
  #expect(drafts.elicitationValues(for: "gone", requestId: "r1").isEmpty)
  let file = folder.appending(path: AgentPromptDrafts.fileName)
  #expect(!FileManager.default.fileExists(atPath: file.path))
}

@MainActor @Test func setLoopReturnsTrueAndStoresConfigWhenAccepted() async throws {
  let client = EngineClient(socket: "/tmp/typed-text-kept.sock")
  client.connected = true
  client.requestStub = { method, params in
    #expect(method == .loopSet)
    return .object([
      "config": .object([
        "prompt": params["prompt"],
        "interval": params["interval"],
        "maxRounds": params["maxRounds"],
        "stopWhen": params["stopWhen"],
        "enabled": params["enabled"],
        "rounds": try JsonValue.encoded(UInt32(0)),
      ])
    ])
  }

  let accepted = await client.setLoop(
    paneId: "p1", prompt: "check status", interval: 60, maxRounds: 5,
    stopWhen: LoopPresentation.defaultStopWhen, enabled: true)

  #expect(accepted)
  #expect(client.problem == nil)
  let stored = try #require(client.paneLoops["p1"])
  let (prompt, interval, maxRounds, stopWhen, enabled) = LoopPresentation.initial(stored)
  #expect(prompt == "check status")
  #expect(interval == 60)
  #expect(maxRounds == 5)
  #expect(stopWhen == LoopPresentation.defaultStopWhen)
  #expect(enabled)
  #expect(stored.rounds == 0)
}

@MainActor @Test func setLoopReturnsFalseAndTellsTheProblemWhenRefused() async {
  let client = EngineClient(socket: "/tmp/typed-text-kept.sock")
  client.connected = true
  client.requestStub = { _, _ in
    throw ClientFailure.remote(ErrorKind.pane_busy.rawValue, "The pane is busy.")
  }

  let accepted = await client.setLoop(
    paneId: "p1", prompt: "check status", interval: 60, maxRounds: 5,
    stopWhen: LoopPresentation.defaultStopWhen, enabled: true)

  #expect(!accepted)
  #expect(client.paneLoops["p1"] == nil)
  #expect(client.problem == "The pane is busy.")
}
