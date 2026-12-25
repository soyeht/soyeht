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

  /// The person said "Read it", the engine took it as `sent-1`, and they stopped while `active` ran.
  static func whileTheWordsWait(active: String? = nil) async throws -> Stop {
    let stop = Stop()
    stop.host.active = active
    try await stop.session.submit("Read it").value
    stop.session.stopTurn()
    try await waitUntil { stop.host.removed == ["sent-1"] }
    #expect(stop.host.cancels == 0, "nobody else's message or turn is taken")
    return stop
  }

  /// The session has looked at the pane with `prompt` as its active one.
  func runs(_ prompt: String?) async throws {
    host.active = prompt
    try await waitUntil { session.state == (prompt == nil ? .idle : .thinking) }
  }
}

@MainActor @Test(arguments: [nil, "another turn"])
func wordsThatWaitAreTakenOutAloneWhenThePersonStops(active: String?) async throws {
  let stop = try await Stop.whileTheWordsWait(active: active)
  // They are answered for: the next stop is for the turn that runs, if one does.
  stop.session.stopTurn()
  #expect(stop.host.cancels == (active == nil ? 0 : 1))
}

@MainActor @Test func aTurnThatBeginsAsItsWordsAreTakenOutIsCancelledOnce() async throws {
  let stop = try await Stop.whileTheWordsWait()
  // The removal found nothing: the turn had begun, and the pane says so only now.
  try await stop.runs("sent-1")
  #expect(stop.host.cancels == 1)
  try await stop.runs(nil)
  try await stop.runs("other")
  #expect(stop.host.cancels == 1)
}

@MainActor @Test func aTurnOfOthersThatBeginsAfterTheStopIsNotCancelled() async throws {
  let stop = try await Stop.whileTheWordsWait()
  try await stop.runs("other")
  #expect(stop.host.cancels == 0)
}

@MainActor @Test func aRemovalThatFailedCancelsNothingLaterAndTheNextStopAsksAgain() async throws {
  let stop = Stop()
  stop.host.removalFails = true
  try await stop.session.submit("Read it").value
  for asked in 1...2 {
    // The second ask comes only when the first is known to have failed.
    try await waitUntil {
      if stop.host.removed.count < asked { stop.session.stopTurn() }
      return stop.host.removed.count == asked
    }
  }
  try await stop.runs("sent-1")
  #expect(stop.host.cancels == 0, "the person was told, and their words go on")
}

@MainActor @Test func aTurnThatRanUnseenIsNotTakenForWordsThatWait() async throws {
  let stop = Stop()
  try await stop.session.submit("Read it").value
  var words = transcriptMessage("m1", "Read it", role: .user)
  words.promptId = "sent-1"
  stop.host.messages = [words]
  try await stop.runs("other")
  stop.session.stopTurn()
  #expect(stop.host.cancels == 1)
}

@MainActor @Test func wordsOnTheirWayToTheEngineAreCancelledWhenThePersonStops() async throws {
  let stop = Stop()
  let sending = stop.session.submit("Read it")
  stop.session.stopTurn()
  #expect(stop.host.cancels == 1)
  try await sending.value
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

/// Through the client itself, whose read of the pane after the words fails: the id is known all the
/// same, and a removal that fails is told.
@MainActor @Test func theClientTakesTheStoppedWordsOutByTheIdTheEngineAnswered() async throws {
  let client = EngineClient(socket: "/tmp/avatar-stop.sock")
  client.connected = true
  var removed: [String] = []
  client.requestStub = { method, params in
    if method == .panePrompt {
      return .object(["promptId": .string("p7"), "queued": .bool(true)])
    }
    if method == .paneQueueRemove {
      removed.append(try params.decoded(PaneQueueRemoveParams.self).promptId)
    }
    throw ClientFailure.remote(ErrorKind.pane_busy.rawValue, "The pane is busy.")
  }
  let session = AvatarPaneSession(
    paneId: "p", workspaceId: "w", avatarId: "a1", host: AvatarClientHost(client), stage: nil,
    preferences: scratchDefaults("avatar-stop"), makeLoop: { fatalError("no voice here") })
  try await session.submit("Read it").value
  session.stopTurn()
  try await waitUntil { client.problem == "The pane is busy." }
  #expect(removed == ["p7"])
}
