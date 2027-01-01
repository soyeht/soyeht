import Foundation
import Observation
import SoyehtProtocol
import Testing
import os

@testable import SoyehtClient
@testable import SoyehtWatchRelay

@MainActor @Test func speakingTextNotifiesObserversAsPlaybackStartsAndEnds() async throws {
  let watch = Companion()
  try await watch.start()
  var finishPlay: CheckedContinuation<Void, Never>?
  watch.speaker.beforeReturning = { await withCheckedContinuation { finishPlay = $0 } }

  var changes = 0
  func observe() -> String? {
    withObservationTracking {
      watch.model.speakingText
    } onChange: {
      MainActor.assumeIsolated { changes += 1 }
    }
  }

  #expect(observe() == nil)
  try await sayAudio(watch, n: 1)
  #expect(changes == 1)
  #expect(observe() == "Say 1.")
  try await watch.eventually { finishPlay != nil }

  finishPlay?.resume()
  try await watch.eventually { watch.phone.played == [1] }
  #expect(changes == 2 && watch.model.speakingText == nil)
}

/// The watch app opens, and the phone's answer to its greeting waits for the caller.
@MainActor private func helloHeld(_ watch: Companion) async throws -> CheckedContinuation<
  Void, Never
> {
  var held: CheckedContinuation<Void, Never>?
  watch.phone.beforeAnswering = { message in
    if case .hello = message { await withCheckedContinuation { held = $0 } }
  }
  watch.model.becameActive()
  try await watch.eventually { held != nil }
  return try #require(held)
}

@MainActor @Test func leavingOrLosingReachWhileHelloIsInFlightClosesTheSession() async throws {
  let watch = Companion()
  let hello = try await helloHeld(watch)
  watch.model.becameInactive()
  hello.resume()
  try await watch.eventually { watch.phone.sent.contains(.bye) }
  #expect(watch.model.connection != .ready)
  try await sayAudio(watch, n: 1)
  #expect(!watch.model.speaking && watch.speaker.heard.isEmpty)

  let dropped = Companion()
  var heldDrop: CheckedContinuation<Void, Never>?
  dropped.phone.beforeAnswering = { message in
    if case .hello = message, heldDrop == nil {
      await withCheckedContinuation { heldDrop = $0 }
    }
  }
  dropped.model.becameActive()
  try await dropped.eventually { heldDrop != nil }
  dropped.phone.isReachable = false
  dropped.phone.onReachabilityChange?()
  dropped.phone.isReachable = true
  dropped.phone.onReachabilityChange?()
  heldDrop?.resume()
  try await dropped.eventually {
    dropped.model.connection == .ready && dropped.phone.sent.contains(.bye)
  }
}

@MainActor @Test func concurrentFaceTransfersDoNotPruneEachOthersStagingFolder() async throws {
  let (url1, id1) = try bundle([WatchFaceFile(path: "avatar.json", bytes: Data("{\"a\":1}".utf8))])
  let (url2, id2) = try bundle([WatchFaceFile(path: "avatar.json", bytes: Data("{\"a\":2}".utf8))])
  let list = [
    WatchWorkspace(workspaceId: "w1", name: "Reading", avatarId: "a1", faceId: id1, faceBytes: 30),
    WatchWorkspace(workspaceId: "w2", name: "Money", avatarId: "a2", faceId: id2, faceBytes: 30),
  ]
  let started = OSAllocatedUnfairLock(initialState: false)
  let watch = Companion(
    list: list,
    validateFace: { _ in
      let first = started.withLock { value -> Bool in
        if value { return false }
        value = true
        return true
      }
      if first { Thread.sleep(forTimeInterval: 0.1) }
    })
  try await watch.start()
  let meta1 = try WatchMessage.face(WatchFace(faceId: id1, avatarId: "a1", bytes: 30))
    .envelope(session: "s")
  let meta2 = try WatchMessage.face(WatchFace(faceId: id2, avatarId: "a2", bytes: 30))
    .envelope(session: "s")
  watch.phone.onFile?(url1, meta1)
  try await watch.eventually { started.withLock { $0 } }
  watch.phone.onFile?(url2, meta2)
  let installer = WatchFaceInstaller(directory: watch.folder, validate: { _ in })
  try await watch.eventually {
    watch.model.faceFolder != nil && installer.folder(of: id2) != nil
  }
  #expect(installer.folder(of: id1) != nil)
  let retries = watch.phone.sent.filter { $0 == .faceRequest(WatchFaceRequest(faceId: id1)) }
  #expect(retries.count <= 1)
}

@MainActor @Test func concurrentHelloNeededRecoverySharesASingleHelloAndStaysInSync()
  async throws
{
  let watch = Companion()
  try await watch.start()
  var firstPrompt = true
  var firstStop = true
  var renewalHellos = 0
  var heldStop: CheckedContinuation<Void, Never>?
  var heldHello: CheckedContinuation<Void, Never>?
  let usual = watch.phone.answer
  watch.phone.answer = { message in
    if isPrompt(message), firstPrompt {
      firstPrompt = false
      return .ack(.refused(WatchAck.Code.helloNeeded))
    }
    if case .stop = message, firstStop {
      firstStop = false
      return .ack(.refused(WatchAck.Code.helloNeeded))
    }
    return usual(message)
  }
  watch.phone.beforeAnswering = { message in
    if case .stop = message, firstStop {
      await withCheckedContinuation { heldStop = $0 }
    } else if case .hello = message {
      renewalHellos += 1
      if renewalHellos == 1 {
        heldStop?.resume()
        heldStop = nil
        await withCheckedContinuation { heldHello = $0 }
      }
    }
  }

  let stopTask = Task { await watch.model.stop() }
  try await watch.eventually { heldStop != nil }
  let sendTask = Task { await watch.model.send("Hi") }
  try await watch.eventually { heldHello != nil }
  try await Task.sleep(for: .milliseconds(30))
  heldHello?.resume()
  await stopTask.value
  await sendTask.value

  #expect(renewalHellos == 1 && watch.model.unsent == nil)
  try await watch.phone.say(
    .reply(WatchReply(workspaceId: "w1", replyId: "r1", text: "OK", clipped: false, final: true)))
  #expect(watch.model.replyText == "OK")
}

@MainActor @Test func sentencesArrivingWhileInputIsOpenDoNotPlayAndStillResolve() async throws {
  let watch = Companion()
  try await watch.start()
  watch.model.inputOpen = true
  try await sayAudio(watch, n: 1)
  try await watch.eventually { watch.phone.played == [1] }
  #expect(watch.speaker.heard.isEmpty && !watch.model.speaking)
}

/// The phone sends a permission question with one answer, "o1".
@MainActor func askOnTheWatch(_ watch: Companion) async throws -> WatchPermissionAsk {
  let ask = WatchPermissionAsk(
    requestId: "r1", title: "Run it?", detail: "",
    options: [WatchPermissionOption(optionId: "o1", kind: "allow_once", name: "Yes")])
  try await watch.phone.say(.state(WatchState(workspaceId: "w1", working: true, ask: ask)))
  return ask
}

@MainActor @Test func aPermissionAnswerThatFailsUpdatesConnectionOrEngineStatus() async throws {
  let watch = Companion()
  try await watch.start()
  let ask = try await askOnTheWatch(watch)

  watch.phone.answer = { _ in .ack(.refused(WatchAck.Code.engineOffline)) }
  await watch.model.answer("o1")
  #expect(watch.model.engine == .offline && watch.model.ask == ask)

  watch.phone.isReachable = false
  await watch.model.answer("o1")
  #expect(watch.model.connection == .phoneUnreachable && watch.model.ask == ask)
}

@MainActor @Test func answeringAPermissionDoesNotClearANewerOneArrivingBeforeAck() async throws {
  let watch = Companion()
  try await watch.start()
  _ = try await askOnTheWatch(watch)
  let ask2 = WatchPermissionAsk(
    requestId: "r2", title: "Next?", detail: "",
    options: [WatchPermissionOption(optionId: "o1", kind: "allow_once", name: "Yes")])
  var held: CheckedContinuation<Void, Never>?
  watch.phone.beforeAnswering = { message in
    if case .permissionAnswer = message { await withCheckedContinuation { held = $0 } }
  }
  let answering = Task { await watch.model.answer("o1") }
  try await watch.eventually { held != nil }
  try await watch.phone.say(.state(WatchState(workspaceId: "w1", working: true, ask: ask2)))
  #expect(watch.model.ask == ask2)
  held?.resume()
  await answering.value
  #expect(watch.model.ask == ask2)
}

@MainActor @Test func sessionEventsArrivingBeforeWelcomeAreNotLostOrOverwritten() async throws {
  let watch = Companion()
  watch.phone.answer = { message in
    if case .hello = message {
      return .welcome(
        WatchWelcome(
          version: 1, codec: "wav", engine: .online, workspaces: welcomeList, selected: "w1",
          state: WatchState(workspaceId: "w1", working: false),
          reply: WatchReply(
            workspaceId: "w1", replyId: "r0", text: "Older", clipped: false, final: true)))
    }
    return .ack(.accepted)
  }
  let hello = try await helloHeld(watch)
  try await watch.phone.say(.state(WatchState(workspaceId: "w1", working: true)))
  try await watch.phone.say(
    .reply(WatchReply(workspaceId: "w1", replyId: "r1", text: "Newer", clipped: false, final: true))
  )
  try await sayAudio(watch, n: 1)
  try await watch.phone.say(
    .sentence(WatchSentence(workspaceId: "w1", replyId: "r1", n: 2, text: "Silent.", speech: nil)))
  hello.resume()
  try await watch.eventually { watch.model.connection == .ready && watch.phone.played == [1, 2] }
  #expect(watch.model.working && watch.model.replyText == "Newer")
  #expect(watch.speaker.heard.count == 1)
}

@MainActor @Test func failedFaceRequestOrDroppedTransferRetriesOnBeat() async throws {
  let faceId = String(repeating: "a", count: 64)
  let list = [
    WatchWorkspace(
      workspaceId: "w1", name: "Reading", avatarId: "a1", faceId: faceId, faceBytes: 20)
  ]
  var clock: Int64 = 1_000
  let beats = Beats()
  let watch = Companion(list: list, now: { clock }, sleep: { _ in await beats.wait() })
  let usual = watch.phone.answer
  var requests = 0
  watch.phone.answer = { message in
    if case .faceRequest = message {
      requests += 1
      return requests == 1 ? .ack(.refused(WatchAck.Code.noFace)) : .ack(.accepted)
    }
    return usual(message)
  }
  try await watch.start()
  try await watch.eventually { requests == 1 }
  await beats.fire()
  try await watch.eventually { requests == 2 }
  clock += Int64(ClientPolicy.watchIdleMs)
  await beats.fire()
  try await watch.eventually { requests == 3 }
}
