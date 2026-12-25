import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// What the person's stop asks of the engine for words whose turn has not begun (contract 20
/// section 6). The voice and the watch both stop through `stopTurn`.
@MainActor private struct Stop {
  let host = AvatarPaneFakeHost()
  let session: AvatarPaneSession

  init() {
    session = AvatarPaneSession(
      paneId: "p", workspaceId: "w", avatarId: "a1", host: host, stage: nil,
      preferences: scratchDefaults("avatar-stop"), makeLoop: { fatalError("no voice here") })
  }
}

@MainActor @Test(arguments: [nil, "another turn"])
func wordsThatWaitAreTakenOutAloneWhenThePersonStops(active: String?) async throws {
  let stop = Stop()
  stop.host.active = active
  try await stop.session.submit("Read it").value
  stop.host.queued = ["other", "sent-1"]
  stop.session.stopTurn()
  #expect(stop.host.removed == ["sent-1"])
  #expect(stop.host.cancels == 0, "nobody else's message or turn is taken")

  // They are gone: the next stop is for the turn that runs, if one does.
  stop.host.queued = ["other"]
  stop.session.stopTurn()
  #expect(stop.host.removed == ["sent-1"])
  #expect(stop.host.cancels == (active == nil ? 0 : 1))
}

@MainActor @Test func aTurnThatBeginsAsItsWordsAreTakenOutIsCancelledOnce() async throws {
  let stop = Stop()
  try await stop.session.submit("Read it").value
  stop.host.queued = ["other", "sent-1"]
  stop.session.stopTurn()
  // The removal found nothing: the turn had begun, and the pane says so only now.
  stop.host.active = "sent-1"
  try await waitUntil { stop.host.cancels == 1 }
  // Another turn, and the end of all, are none of it.
  for prompt in ["other", "sent-1", nil] {
    stop.host.active = prompt
    try await Task.sleep(for: .milliseconds(30))
  }
  #expect(stop.host.cancels == 1)
}

@MainActor @Test func aTurnOfOthersThatBeginsAfterTheStopIsNotCancelled() async throws {
  let stop = Stop()
  try await stop.session.submit("Read it").value
  stop.host.queued = ["other", "sent-1"]
  stop.session.stopTurn()
  stop.host.active = "other"
  try await waitUntil { stop.session.state == .thinking }
  #expect(stop.host.cancels == 0)
}

@MainActor @Test func wordsOnTheirWayToTheEngineAreCancelledWhenThePersonStops() async throws {
  let stop = Stop()
  let sending = stop.session.submit("Read it")
  stop.session.stopTurn()
  #expect(stop.host.cancels == 1)
  try await sending.value
  stop.session.stopTurn()
  #expect(stop.host.cancels == 1, "the engine has them, and nothing of theirs waits or runs")
}

@MainActor @Test func aTurnThatHasBegunIsCancelledAlsoWhileTheQueueStillNamesIt() async throws {
  let stop = Stop()
  try await stop.session.submit("Read it").value
  (stop.host.active, stop.host.queued) = ("sent-1", ["sent-1"])
  stop.session.stopTurn()
  #expect(stop.host.cancels == 1)
  #expect(stop.host.removed.isEmpty)
}

@MainActor @Test func wordsTheEngineRefusedLeaveNothingToCancel() async throws {
  let stop = Stop()
  stop.host.refusal = CancellationError()
  await #expect(throws: CancellationError.self) {
    try await stop.session.submit("Read it").value
  }
  stop.session.stopTurn()
  #expect(stop.host.cancels == 0)
}

/// Through the client itself: the id is the one the engine answered, and the queue the one it listed.
@MainActor @Test func theClientTakesTheStoppedWordsOutOfTheEnginesQueueByTheirId() async throws {
  let client = EngineClient(socket: "/tmp/avatar-stop.sock")
  client.connected = true
  var asked: [RequestMethod] = []
  var removed: [String] = []
  client.requestStub = { method, params in
    asked.append(method)
    switch method {
    case .panePrompt: return .object(["promptId": .string("p7"), "queued": .bool(true)])
    case .paneTranscript: return .object(["items": .array([])])
    case .paneQueueList:
      let items = ["other", "p7"].map { id in
        JsonValue.object([
          "promptId": .string(id), "text": .string(id), "origin": .string("human"),
          "status": .string("queued"), "queuedAt": .string("2026-12-24T10:00:00Z"),
        ])
      }
      return .object(["items": .array(items), "draft": .bool(false)])
    case .paneQueueRemove:
      let id = try params.decoded(PaneQueueRemoveParams.self).promptId
      removed.append(id)
      return .object(["promptId": .string(id), "removed": .bool(true)])
    default: throw ClientFailure.remote(ErrorKind.not_found.rawValue, "not asked here")
    }
  }
  try client.applyPaneCreated(
    PaneCreatedEvent(
      eventId: "1", at: "2026-12-24T10:00:00Z",
      pane: PaneLayoutFixture.pane("p", workspace: "w", mode: .agent)))
  let session = AvatarPaneSession(
    paneId: "p", workspaceId: "w", avatarId: "a1", host: AvatarClientHost(client), stage: nil,
    preferences: scratchDefaults("avatar-stop"), makeLoop: { fatalError("no voice here") })
  try await session.submit("Read it").value
  session.stopTurn()
  try await waitUntil { !removed.isEmpty }
  #expect(removed == ["p7"])
  #expect(!asked.contains(.paneCancel))
}
