import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient
@testable import SoyehtVoice
@testable import SoyehtWatchRelay

/// The watch app's side of the relay against a fake phone, a fake speaker and a folder of its own
/// (contract 21): the words and the faces come from the contract, the time from the test.
@MainActor final class FakePhone: WatchPhoneLink {
  var isReachable = true
  var receivedContext: WatchEnvelope?
  var receive: (@MainActor (WatchEnvelope) async -> WatchEnvelope?)?
  var onContext: (@MainActor (WatchEnvelope) -> Void)?
  var onFile: (@MainActor (URL, WatchEnvelope) -> Void)?
  var onReachabilityChange: (@MainActor () -> Void)?
  var sent: [WatchMessage] = []
  var session = ""
  var sequence = 0
  /// What the phone answers to each message of the watch.
  var answer: (WatchMessage) -> WatchMessage? = { _ in .ack(.accepted) }
  /// Optional sequence number for the phone's reply envelope.
  var replySequence: (WatchMessage) -> Int? = { _ in nil }
  /// Waited for before a prompt is answered, when set: what the phone takes to answer.
  var beforeAnswering: ((WatchMessage) async -> Void)?
  /// How many messages did not go because the phone was not reachable.
  var refusedForReach = 0

  func send(_ envelope: WatchEnvelope) async throws -> WatchEnvelope? {
    guard isReachable else {
      refusedForReach += 1
      throw WatchLinkError.unreachable
    }
    session = envelope.session
    let message = try WatchMessage(envelope: envelope, versions: 1...Int.max)
    sent.append(message)
    await beforeAnswering?(message)
    return try answer(message).map {
      try $0.envelope(session: envelope.session, sequence: replySequence(message))
    }
  }

  /// The phone says something to the watch.
  func say(_ message: WatchMessage) async throws {
    sequence += 1
    let order = message.orderKey != nil ? sequence : nil
    _ = await receive?(try message.envelope(session: session, sequence: order))
  }

  /// The key of each prompt the watch sent.
  var promptKeys: [String] {
    sent.compactMap { if case .prompt(let value) = $0 { value.key } else { nil } }
  }

  var played: [Int] {
    sent.compactMap { if case .speechPlayed(let value) = $0 { value.n } else { nil } }
  }
}

@MainActor final class FakeSpeaker: WatchSpeechPlayer {
  var heard: [Data] = []
  var stops = 0
  var position = 0.0
  var level: Float = 0
  var outcome = WatchPlayback.played
  var beforeReturning: (@MainActor () async -> Void)?
  func play(_ wav: Data) async -> WatchPlayback {
    heard.append(wav)
    await beforeReturning?()
    return outcome
  }
  func stop() { stops += 1 }
}

let welcomeList = [
  WatchWorkspace(workspaceId: "w1", name: "Reading", avatarId: "a1"),
  WatchWorkspace(workspaceId: "w2", name: "Money", avatarId: "a2"),
]

@MainActor final class Companion {
  let phone = FakePhone()
  let speaker = FakeSpeaker()
  let folder = FileManager.default.temporaryDirectory.appending(path: "watch-\(UUID().uuidString)")
  let model: WatchCompanion

  init(
    state: WatchState? = nil, engine: WatchEngineStatus = .online,
    list: [WatchWorkspace] = welcomeList, memory: WatchTransientSelection = .init(),
    validateFace: (@Sendable (URL) throws -> Void)? = { _ in },
    sleep: @escaping @Sendable (Int) async throws -> Void = { _ in
      try await Task.sleep(for: .seconds(3600))
    }
  ) {
    let phone = phone
    phone.answer = { message in
      switch message {
      case .hello:
        .welcome(
          WatchWelcome(
            version: 1, codec: "wav", engine: engine, workspaces: list,
            selected: list.isEmpty ? nil : "w1",
            state: list.isEmpty ? nil : state ?? WatchState(workspaceId: "w1", working: false)))
      case .select(let value): .state(WatchState(workspaceId: value.workspaceId, working: false))
      default: .ack(.accepted)
      }
    }
    let folder = folder
    let installer =
      validateFace.map { WatchFaceInstaller(directory: folder, validate: $0) }
      ?? WatchFaceInstaller(directory: folder)
    model = WatchCompanion(
      link: phone, player: speaker, installer: installer,
      watchId: "watch-1", memory: memory, now: { 1_000 }, sleep: sleep)
  }

  func eventually(_ condition: @MainActor () -> Bool) async throws {
    try await waitUntil(condition)
  }

  /// The phone sends its list of workspaces, as it does when the engine is back.
  func listComes() async throws {
    try await phone.say(
      .workspaces(WatchWorkspaceList(engine: .online, workspaces: welcomeList)))
  }

  /// The list comes back, and the first workspace is shown again.
  func listComesBack() async throws {
    try await listComes()
    try await eventually { model.selected == "w1" }
  }

  /// The phone takes the prompt now: what was kept goes again, with the key it had.
  func resendAfterTheKeptPromptWasAccepted() async {
    phone.answer = { _ in .ack(.accepted) }
    await model.resend()
    #expect(model.unsent == nil)
    #expect(phone.promptKeys.count == 2 && phone.promptKeys[0] == phone.promptKeys[1])
  }

  func start() async throws {
    model.becameActive()
    try await eventually { model.connection == .ready }
  }
}

@MainActor @Test func aWatchThatBecomesActiveAsksForASessionAndShowsWhatTheWelcomeSays()
  async throws
{
  let state = WatchState(workspaceId: "w1", working: true)
  let watch = Companion(state: state)
  try await watch.start()
  guard case .hello(let hello)? = watch.phone.sent.first else {
    throw WatchRelayError.malformed("")
  }
  #expect(hello.watchId == "watch-1" && hello.codecs == ["wav"] && hello.version == 1)
  #expect(watch.model.workspaces == welcomeList && watch.model.selected == "w1")
  #expect(watch.model.working && watch.model.mood == .thinking && watch.model.statusLine == nil)
}

@MainActor @Test func aPhoneThatIsAwayLeavesAStillFaceWithTheWordsOfTheContract() async throws {
  let watch = Companion()
  watch.phone.isReachable = false
  watch.model.becameActive()
  #expect(watch.model.statusLine == "iPhone not reachable" && watch.model.isStill)
  watch.phone.isReachable = true
  watch.phone.onReachabilityChange?()
  try await watch.eventually { watch.model.connection == .ready }
  #expect(watch.model.statusLine == nil && !watch.model.isStill)
  watch.phone.isReachable = false
  watch.phone.onReachabilityChange?()
  #expect(watch.model.statusLine == WatchWording.phoneUnreachable)

  let offline = Companion(engine: .offline)
  try await offline.start()
  #expect(offline.model.statusLine == "The computer is not reachable")
}

@MainActor @Test func aVersionThePhoneDoesNotSpeakIsSaidInWords() async throws {
  let watch = Companion()
  watch.phone.answer = { _ in .ack(WatchAck(ok: false, code: "unsupported_version", versions: [3]))
  }
  watch.model.becameActive()
  try await watch.eventually { watch.model.connection == .versionMismatch(phoneIsOlder: false) }
  #expect(watch.model.statusLine == "Update Soyeht on the watch")
}

@MainActor @Test func whatThePersonTypedIsKeptWhenItDoesNotGetThereAndSentAgainWithItsKey()
  async throws
{
  let watch = Companion()
  try await watch.start()
  let hello = watch.phone.answer
  watch.phone.answer = { message in
    if case .prompt = message { return .ack(.refused("engine_offline")) }
    return hello(message)
  }
  await watch.model.send("  Read chapter two  ")
  #expect(watch.model.unsent == "Read chapter two" && watch.model.engine == .offline)
  #expect(watch.model.statusLine == "The computer is not reachable")
  await watch.resendAfterTheKeptPromptWasAccepted()

  // A phone that does not answer keeps it too.
  watch.phone.isReachable = false
  await watch.model.send("Again")
  #expect(watch.model.unsent == "Again" && watch.model.connection == .phoneUnreachable)
}

@MainActor @Test func sentencesPlayInOrderAndEachIsSaidPlayedAsTheContractAsks() async throws {
  let watch = Companion()
  try await watch.start()
  func speech(_ bytes: Int) -> WatchSpeech {
    WatchSpeech(
      codec: "wav", sampleRate: 16_000, bytes: bytes, chunks: WatchSpeechChunks.count(for: bytes))
  }
  let audio = Data(repeating: 7, count: 40_000)
  try await watch.phone.say(
    .sentence(
      WatchSentence(workspaceId: "w1", replyId: "m", n: 1, text: "One.", speech: speech(40_000))))
  try await watch.phone.say(
    .sentence(WatchSentence(workspaceId: "w1", replyId: "m", n: 2, text: "Two.", speech: nil)))
  #expect(watch.model.speaking)
  // The audio of the first arrives late and out of order; the second has none and waits its turn.
  let parts = WatchSpeechChunks.split(audio)
  try await watch.phone.say(.speechChunk(WatchSpeechChunk(n: 1, index: 1, bytes: parts[1])))
  #expect(watch.speaker.heard.isEmpty)
  try await watch.phone.say(.speechChunk(WatchSpeechChunk(n: 1, index: 0, bytes: parts[0])))
  try await watch.eventually { watch.phone.played == [1, 2] }
  #expect(watch.speaker.heard == [audio])
  try await watch.eventually { !watch.model.speaking }
}

/// A watch whose first sentence is announced and whose audio is on the way.
@MainActor private func speakingWatch() async throws -> Companion {
  let watch = Companion()
  try await watch.start()
  try await watch.phone.say(
    .sentence(
      WatchSentence(
        workspaceId: "w1", replyId: "m", n: 1, text: "One.",
        speech: WatchSpeech(codec: "wav", sampleRate: 16_000, bytes: 40_000, chunks: 2))))
  return watch
}

@MainActor @Test func stoppingSilencesTheWatchAndTellsThePhone() async throws {
  let watch = try await speakingWatch()
  await watch.model.stop()
  #expect(watch.phone.sent.contains(.stop(WatchSelect(workspaceId: "w1"))))
  #expect(watch.speaker.stops > 0 && !watch.model.speaking)
  // What was announced before the stop is not played when its audio arrives.
  try await watch.phone.say(
    .speechChunk(WatchSpeechChunk(n: 1, index: 0, bytes: Data(count: 32_768))))
  try await Task.sleep(for: .milliseconds(50))
  #expect(watch.speaker.heard.isEmpty)
}

@MainActor @Test func aQuestionIsAnsweredFromTheWatchOnlyWhileItIsThere() async throws {
  let watch = Companion()
  try await watch.start()
  await watch.model.answer("o1")
  #expect(!watch.phone.sent.contains { if case .permissionAnswer = $0 { true } else { false } })
  let ask = WatchPermissionAsk(
    requestId: "r1", title: "Run it?", detail: "",
    options: [WatchPermissionOption(optionId: "o1", kind: "allow_once", name: "Yes")])
  try await watch.phone.say(.state(WatchState(workspaceId: "w1", working: true, ask: ask)))
  #expect(watch.model.ask == ask)
  await watch.model.answer("o1")
  #expect(
    watch.phone.sent.contains(
      .permissionAnswer(WatchPermissionAnswer(workspaceId: "w1", requestId: "r1", optionId: "o1"))))
  #expect(watch.model.ask == nil)
}

@MainActor @Test func aWorkspaceIsPickedAndThePhoneIsToldWhichOne() async throws {
  let watch = Companion()
  try await watch.start()
  try await watch.phone.say(
    .reply(WatchReply(workspaceId: "w1", replyId: "m", text: "Hello", clipped: false, final: true)))
  #expect(watch.model.replyText == "Hello")
  await watch.model.choose("w2")
  #expect(watch.model.selected == "w2" && watch.model.replyText.isEmpty)
  #expect(watch.phone.sent.contains(.select(WatchSelect(workspaceId: "w2"))))
}

func bundle(_ files: [WatchFaceFile]) throws -> (URL, String) {
  let packed = try WatchFaceBundle.pack(files)
  let url = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
  try packed.write(to: url)
  return (url, WatchFaceBundle.id(of: packed))
}

@Test func aFacePackageIsCheckedAndUnpackedInsideItsFolderOnly() throws {
  let installer = WatchFaceInstaller(
    directory: FileManager.default.temporaryDirectory.appending(path: "faces-\(UUID().uuidString)"),
    validate: { _ in })
  let good = [
    WatchFaceFile(path: "avatar.json", bytes: Data("{}".utf8)),
    WatchFaceFile(path: "frames/blink.png", bytes: Data([1, 2])),
  ]
  let (url, id) = try bundle(good)
  let folder = try installer.install(bundleAt: url, faceId: id)
  #expect(try Data(contentsOf: folder.appending(path: "frames/blink.png")) == Data([1, 2]))
  #expect(installer.folder(of: id) == folder)

  // The hash must be the one asked for, the document must be there, and nothing leaves the folder.
  let other = try bundle([WatchFaceFile(path: "avatar.json", bytes: Data("{ }".utf8))])
  #expect(throws: WatchFaceInstaller.Failure.wrongHash) {
    try installer.install(bundleAt: other.0, faceId: id.reversed().map(String.init).joined())
  }
  let none = try bundle([WatchFaceFile(path: "base.png", bytes: Data([1]))])
  #expect(throws: WatchFaceInstaller.Failure.noDocument) {
    try installer.install(bundleAt: none.0, faceId: none.1)
  }
  var raw = Data("SYWF".utf8)
  raw.append(contentsOf: [0, 1, 0, 2] + Array("..".utf8) + [0, 0, 0, 0])
  let crafted = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
  try raw.write(to: crafted)
  #expect(throws: WatchFaceInstaller.Failure.notABundle) {
    try installer.install(bundleAt: crafted, faceId: WatchFaceBundle.id(of: raw))
  }
  installer.prune(keeping: [])
  #expect(installer.folder(of: id) == nil)
}

@MainActor @Test func theFaceOfTheSelectedWorkspaceIsAskedForAndLoadedOnlyWhenItsHashHolds()
  async throws
{
  let doc = WatchFaceFile(path: "avatar.json", bytes: Data("{}".utf8))
  let packed = try WatchFaceBundle.pack([doc])
  let faceId = WatchFaceBundle.id(of: packed)
  let watch = Companion()
  let list = [
    WatchWorkspace(
      workspaceId: "w1", name: "Reading", avatarId: "a1", faceId: faceId, faceBytes: packed.count)
  ]
  watch.phone.receivedContext = try WatchMessage.workspaces(
    WatchWorkspaceList(engine: .online, workspaces: list)
  ).envelope(session: WatchEnvelope.contextSession)
  watch.phone.onContext?(watch.phone.receivedContext!)
  #expect(watch.model.workspaces == list && watch.model.faceFolder == nil)

  watch.phone.answer = { message in
    if case .hello = message {
      return .welcome(
        WatchWelcome(
          version: 1, codec: "wav", engine: .online, workspaces: list, selected: "w1", state: nil))
    }
    return .ack(.accepted)
  }
  try await watch.start()
  try await watch.eventually {
    watch.phone.sent.contains(.faceRequest(WatchFaceRequest(faceId: faceId)))
  }
  let meta = try WatchMessage.face(WatchFace(faceId: faceId, avatarId: "a1", bytes: packed.count))
    .envelope(session: "old-session")
  let wrong = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
  try Data("not the bundle".utf8).write(to: wrong)
  watch.phone.onFile?(wrong, meta)
  try await Task.sleep(for: .milliseconds(100))
  #expect(watch.model.faceFolder == nil)
  let right = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
  try packed.write(to: right)
  watch.phone.onFile?(right, meta)
  try await watch.eventually { watch.model.faceFolder != nil }
}

@MainActor @Test func aNumberThatSkipsIsNotWaitedForAndTimingsOfUnknownKindsAreLeftOut()
  async throws
{
  let watch = Companion()
  try await watch.start()
  let timings = [
    WatchTiming(kind: "word", text: "Hi", ms: 0), WatchTiming(kind: "viseme", text: "A", ms: 10),
  ]
  let speech = WatchSpeech(
    codec: "wav", sampleRate: 16_000, bytes: 100, chunks: 1, timings: timings)
  try await watch.phone.say(
    .sentence(WatchSentence(workspaceId: "w1", replyId: "m", n: 3, text: "Hi.", speech: speech)))
  try await watch.phone.say(.speechChunk(WatchSpeechChunk(n: 3, index: 0, bytes: Data(count: 100))))
  try await watch.eventually { watch.phone.played == [3] }
  #expect(watch.model.timings == [timings[0]])
  #expect(WatchTiming.known(timings) == [timings[0]])
}

@MainActor @Test func aWatchThatWakesWithNoWorkspaceShowsTheOneItShowedLastWhenTheListComes()
  async throws
{
  // The phone had no list when the session began (the engine was just lost): nothing is shown, and
  // what is typed is kept.
  let memory = WatchTransientSelection(workspaceId: "w2")
  let watch = Companion(list: [], memory: memory)
  try await watch.start()
  #expect(watch.model.selected == nil)
  await watch.model.send("Read chapter two")
  #expect(watch.model.unsent == "Read chapter two")
  #expect(!watch.phone.sent.contains { if case .prompt = $0 { true } else { false } })

  // The list comes: the workspace shown last is shown again, and the phone is told.
  try await watch.listComes()
  try await watch.eventually { watch.phone.sent.contains(.select(WatchSelect(workspaceId: "w2"))) }
  #expect(watch.model.selected == "w2")
  await watch.model.resend()
  #expect(watch.model.unsent == nil)
  #expect(
    watch.phone.sent.contains {
      if case .prompt(let value) = $0 { value.workspaceId == "w2" } else { false }
    })

  // An empty list keeps what was remembered; with nothing remembered the first is shown.
  try await watch.phone.say(.workspaces(WatchWorkspaceList(engine: .offline, workspaces: [])))
  #expect(watch.model.selected == nil && memory.workspaceId == "w2")
  let fresh = Companion(list: [])
  try await fresh.start()
  try await fresh.phone.say(
    .workspaces(WatchWorkspaceList(engine: .online, workspaces: welcomeList)))
  try await fresh.eventually { fresh.model.selected == "w1" }
}

@MainActor @Test func whatWasTypedForOneWorkspaceDoesNotFollowThePersonToAnother() async throws {
  let watch = Companion()
  try await watch.start()
  watch.phone.answer = { _ in .ack(.refused("engine_offline")) }
  await watch.model.send("For Reading")
  #expect(watch.model.unsent == "For Reading")
  await watch.model.choose("w2")
  #expect(watch.model.unsent == nil)
}

@MainActor @Test func aSentenceThatCouldNotPlayIsSaidPlayedAndOneThatWasStoppedIsNot() async throws
{
  let watch = Companion()
  try await watch.start()
  func say(_ n: Int) async throws {
    try await watch.phone.say(
      .sentence(
        WatchSentence(
          workspaceId: "w1", replyId: "m", n: n, text: "One.",
          speech: WatchSpeech(codec: "wav", sampleRate: 16_000, bytes: 100, chunks: 1))))
    try await watch.phone.say(
      .speechChunk(WatchSpeechChunk(n: n, index: 0, bytes: Data(count: 100))))
  }
  watch.speaker.outcome = .failed
  try await say(1)
  try await watch.eventually { watch.phone.played == [1] }
  watch.speaker.outcome = .stopped
  try await say(2)
  try await watch.eventually { watch.speaker.heard.count == 2 && !watch.model.speaking }
  #expect(watch.phone.played == [1])
}

@MainActor @Test func theFaceStopsListeningWhenTheAppIsActiveAgain() async throws {
  let watch = Companion()
  try await watch.start()
  watch.model.inputOpen = true
  #expect(watch.model.mood == .listening)
  watch.model.becameActive()
  #expect(!watch.model.inputOpen)
}

/// What a beat of the keep-alive waits for: the test says when it comes.
private actor Beats {
  private var waiting: CheckedContinuation<Void, Never>?
  func wait() async { await withCheckedContinuation { waiting = $0 } }
  func fire() {
    waiting?.resume()
    waiting = nil
  }
}

func isPrompt(_ message: WatchMessage) -> Bool {
  if case .prompt = message { true } else { false }
}

@MainActor @Test func whatWasTypedStaysWhenThePhoneLosesItsListAndComesBack() async throws {
  // The engine is offline for the prompt, then the phone's list goes empty (a phone in a pocket)
  // and comes back: the text is still there, for the same workspace, and goes with its key.
  let watch = Companion()
  try await watch.start()
  watch.phone.answer = { message in
    isPrompt(message) ? .ack(.refused(WatchAck.Code.engineOffline)) : .ack(.accepted)
  }
  await watch.model.send("Read chapter two")
  #expect(watch.model.unsent == "Read chapter two")
  try await watch.phone.say(.workspaces(WatchWorkspaceList(engine: .offline, workspaces: [])))
  #expect(watch.model.selected == nil && watch.model.unsent == "Read chapter two")
  try await watch.listComesBack()
  #expect(watch.model.unsent == "Read chapter two")
  await watch.resendAfterTheKeptPromptWasAccepted()
}

@MainActor @Test func aSessionThePhoneLostAndAnEmptyWelcomeDoNotTakeWhatWasTypedAway() async throws
{
  let watch = Companion()
  try await watch.start()
  var prompts = 0
  watch.phone.answer = { message in
    switch message {
    case .prompt:
      prompts += 1
      return prompts == 1
        ? .ack(.refused(WatchAck.Code.helloNeeded)) : .ack(.refused(WatchAck.Code.engineOffline))
    case .hello:
      return .welcome(
        WatchWelcome(
          version: 1, codec: "wav", engine: .offline, workspaces: [], selected: nil, state: nil))
    default: return .ack(.accepted)
    }
  }
  await watch.model.send("Read chapter two")
  #expect(watch.model.selected == nil && watch.model.unsent == "Read chapter two")
  try await watch.listComesBack()
  #expect(watch.model.unsent == "Read chapter two")
}

@MainActor @Test func aWorkspaceRememberedThatIsNoLongerListedGivesWayToTheFirst() async throws {
  let memory = WatchTransientSelection(workspaceId: "gone")
  let watch = Companion(list: [], memory: memory)
  try await watch.start()
  try await watch.listComesBack()
  #expect(memory.workspaceId == "w1")
}

/// A prompt waits for the phone; while it does, a second one is typed and refused (the engine is
/// offline); then the phone answers the first with `firstAnswer`.
@MainActor private func aSecondPromptWhileTheFirstWaits(firstAnswer: WatchMessage) async throws
  -> Companion
{
  let watch = Companion()
  try await watch.start()
  var held: CheckedContinuation<Void, Never>?
  var prompts = 0
  watch.phone.beforeAnswering = { message in
    guard isPrompt(message) else { return }
    prompts += 1
    // The first prompt waits for the phone; the second is refused at once.
    if prompts == 1 { await withCheckedContinuation { held = $0 } }
  }
  watch.phone.answer = { message in
    guard isPrompt(message) else { return .ack(.accepted) }
    return prompts == 1 ? firstAnswer : .ack(.refused(WatchAck.Code.engineOffline))
  }
  let first = Task { await watch.model.send("First") }
  try await watch.eventually { held != nil }
  prompts = 2
  await watch.model.send("Second")
  #expect(watch.model.unsent == "Second")
  prompts = 1
  held?.resume()
  await first.value
  return watch
}

@MainActor @Test func theAnswerToAnEarlierPromptDoesNotTakeAwayALaterOneOfTheSameWorkspace()
  async throws
{
  let watch = try await aSecondPromptWhileTheFirstWaits(firstAnswer: .ack(.accepted))
  #expect(watch.model.unsent == "Second")
}

@MainActor @Test func aRefusalOfAnEarlierPromptDoesNotTakeTheKeyOfALaterOne() async throws {
  let watch = try await aSecondPromptWhileTheFirstWaits(
    firstAnswer: .ack(.refused(WatchAck.Code.refused)))
  watch.phone.answer = { _ in .ack(.accepted) }
  await watch.model.resend()
  // The text kept is sent again with the key it had, not with a new one.
  let keys = watch.phone.promptKeys
  #expect(keys.count == 3 && keys[1] == keys[2] && keys[0] != keys[1])
  #expect(watch.model.unsent == nil)
}

/// The first attempt to tell the phone has failed (it was not reachable); then it is reachable
/// again and a beat comes.
@MainActor private func theNextBeatAfterAFailedAttempt(_ watch: Companion, _ beats: Beats)
  async throws
{
  try await watch.eventually { watch.phone.refusedForReach >= 1 }
  let told = watch.phone.sent.filter { if case .select = $0 { true } else { false } }.count
  #expect(told == 0)
  watch.phone.isReachable = true
  await beats.fire()
  try await watch.eventually {
    watch.phone.sent.contains { if case .select = $0 { true } else { false } }
  }
}

@MainActor @Test func aPickThePhoneDidNotHearIsToldAgainOnTheNextBeat() async throws {
  let beats = Beats()
  let watch = Companion(list: [], sleep: { _ in await beats.wait() })
  try await watch.start()
  watch.phone.isReachable = false
  try await watch.listComesBack()
  try await theNextBeatAfterAFailedAttempt(watch, beats)
  #expect(watch.phone.sent.contains(.select(WatchSelect(workspaceId: "w1"))))
}

@MainActor @Test func aChoiceThePhoneDidNotHearIsToldAgainOnTheNextBeat() async throws {
  let beats = Beats()
  let watch = Companion(sleep: { _ in await beats.wait() })
  try await watch.start()
  watch.phone.isReachable = false
  await watch.model.choose("w2")
  #expect(watch.model.selected == "w2")
  try await theNextBeatAfterAFailedAttempt(watch, beats)
  #expect(watch.phone.sent.contains(.select(WatchSelect(workspaceId: "w2"))))
}

@MainActor @Test func aPhoneThatAnswersAgainIsNoLongerSaidToBeAway() async throws {
  // A send fails with no change of reach for the system to tell: the next answer says it is there.
  let watch = Companion()
  try await watch.start()
  watch.phone.isReachable = false
  await watch.model.send("Read chapter two")
  #expect(watch.model.connection == .phoneUnreachable && watch.model.unsent != nil)
  watch.phone.isReachable = true
  await watch.model.resend()
  #expect(watch.model.connection == .ready && watch.model.statusLine == nil)
  #expect(watch.model.unsent == nil)
}

func sayAudio(_ watch: Companion, n: Int, workspace: String = "w1") async throws {
  let bytes = Data(repeating: UInt8(n), count: 100)
  try await watch.phone.say(
    .sentence(
      WatchSentence(
        workspaceId: workspace, replyId: "m", n: n, text: "Say \(n).",
        speech: WatchSpeech(codec: "wav", sampleRate: 16_000, bytes: bytes.count, chunks: 1))))
  try await watch.phone.say(.speechChunk(WatchSpeechChunk(n: n, index: 0, bytes: bytes)))
}

@MainActor @Test func aNewWelcomeResetsSpeechNumberingSoTheNewSessionPlaysFromOne() async throws {
  let watch = Companion()
  try await watch.start()
  try await sayAudio(watch, n: 1)
  try await sayAudio(watch, n: 2)
  try await watch.eventually { watch.phone.played == [1, 2] }
  watch.model.becameInactive()
  watch.model.becameActive()
  try await watch.eventually { watch.model.connection == .ready }
  try await sayAudio(watch, n: 1)
  try await watch.eventually { watch.phone.played == [1, 2, 1] }
  #expect(watch.speaker.heard.count == 3)
}

@MainActor @Test func fallingBackWhenTheSelectedWorkspaceDisappearsTellsThePhone() async throws {
  let watch = Companion()
  try await watch.start()
  await watch.model.choose("w2")
  watch.phone.sent = []
  try await watch.phone.say(
    .workspaces(WatchWorkspaceList(engine: .online, workspaces: [welcomeList[0]])))
  try await watch.eventually { watch.phone.sent.contains(.select(WatchSelect(workspaceId: "w1"))) }
  #expect(watch.model.selected == "w1")
}

@MainActor @Test func renewingASessionKeepsTheShownWorkspaceAndNeverSendsForAnother() async throws {
  let watch = Companion()
  try await watch.start()
  await watch.model.choose("w2")
  watch.phone.answer = { _ in .ack(.refused(WatchAck.Code.engineOffline)) }
  await watch.model.send("For Money")
  #expect(watch.model.unsent == "For Money")
  var prompts = 0
  watch.phone.answer = { message in
    switch message {
    case .hello:
      return .welcome(
        WatchWelcome(
          version: 1, codec: "wav", engine: .online, workspaces: welcomeList, selected: "w1",
          state: WatchState(workspaceId: "w1", working: false)))
    case .select(let v):
      return .state(WatchState(workspaceId: v.workspaceId, working: false))
    case .prompt:
      prompts += 1
      return prompts == 1 ? .ack(.refused(WatchAck.Code.helloNeeded)) : .ack(.accepted)
    default: return .ack(.accepted)
    }
  }
  await watch.model.resend()
  #expect(watch.model.selected == "w2" && watch.model.unsent == nil)
  try await watch.eventually { watch.phone.sent.contains(.select(WatchSelect(workspaceId: "w2"))) }
  // When w2 is gone on renewal, the prompt is never sent for w2 while showing w1.
  watch.phone.sent = []
  watch.phone.answer = { message in
    switch message {
    case .hello:
      .welcome(
        WatchWelcome(
          version: 1, codec: "wav", engine: .online, workspaces: [welcomeList[0]], selected: "w1",
          state: WatchState(workspaceId: "w1", working: false)))
    case .prompt: .ack(.refused(WatchAck.Code.helloNeeded))
    default: .ack(.accepted)
    }
  }
  await watch.model.send("Gone")
  #expect(watch.model.selected == "w1" && watch.model.connection == .ready)
  #expect(watch.phone.sent.filter(isPrompt).count == 1)
}

@MainActor @Test func switchingToAnAvatarWithoutAFaceClearsTheOldFace() async throws {
  let (url, faceId) = try bundle([WatchFaceFile(path: "avatar.json", bytes: Data("{}".utf8))])
  let withFace = [
    WatchWorkspace(
      workspaceId: "w1", name: "Reading", avatarId: "a1", faceId: faceId, faceBytes: 20)
  ]
  let watch = Companion(list: withFace)
  try await watch.start()
  let meta = try WatchMessage.face(WatchFace(faceId: faceId, avatarId: "a1", bytes: 20))
    .envelope(session: "s")
  watch.phone.onFile?(url, meta)
  try await watch.eventually { watch.model.faceFolder != nil }
  try await watch.phone.say(
    .workspaces(
      WatchWorkspaceList(
        engine: .online,
        workspaces: [WatchWorkspace(workspaceId: "w1", name: "Reading", avatarId: "a2")])))
  #expect(watch.model.faceFolder == nil)
}

@MainActor @Test func anOverlongPromptSaysSoWithoutMarkingThePhoneUnreachable() async throws {
  let watch = Companion()
  try await watch.start()
  await watch.model.send(String(repeating: "a", count: ClientPolicy.watchPromptChars + 1))
  #expect(watch.model.notice == WatchWording.promptTooLong)
  #expect(watch.model.connection == .ready && watch.model.unsent == nil)
  #expect(!watch.phone.sent.contains(where: isPrompt))
}

@MainActor @Test func aStaleStateAnswerToSelectDoesNotOverwriteANewerPushedState() async throws {
  let watch = Companion()
  try await watch.start()
  var held: CheckedContinuation<Void, Never>?
  watch.phone.replySequence = { if case .select = $0 { 1 } else { nil } }
  watch.phone.answer = { message in
    if case .select(let v) = message {
      return .state(WatchState(workspaceId: v.workspaceId, working: true))
    }
    return .ack(.accepted)
  }
  watch.phone.beforeAnswering = { message in
    if case .select = message { await withCheckedContinuation { held = $0 } }
  }
  let picking = Task { await watch.model.choose("w2") }
  try await watch.eventually { held != nil }
  watch.phone.sequence = 1
  try await watch.phone.say(.state(WatchState(workspaceId: "w2", working: false)))
  held?.resume()
  await picking.value
  #expect(!watch.model.working)
}

@MainActor @Test func aSecondChoiceIsToldAsSoonAsTheFirstIsAnswered() async throws {
  let watch = Companion()
  try await watch.start()
  watch.phone.beforeAnswering = { [model = watch.model] message in
    guard message == .select(WatchSelect(workspaceId: "w2")) else { return }
    await model.choose("w1")
  }
  await watch.model.choose("w2")
  #expect(watch.phone.sent.last == .select(WatchSelect(workspaceId: "w1")))
}

@MainActor @Test func replyingStopsPlaybackOnTheWatch() async throws {
  let watch = try await speakingWatch()
  #expect(watch.model.speaking)
  watch.model.inputOpen = true
  #expect(!watch.model.speaking && watch.speaker.stops > 0)
  try await watch.eventually { watch.phone.played == [1] }
}

@MainActor @Test func aFaceIsValidatedBeforeInstallPrunesUnusedFacesAndCanBeRetried() async throws {
  let (badUrl, badId) = try bundle([WatchFaceFile(path: "avatar.json", bytes: Data("{}".utf8))])
  let list = [
    WatchWorkspace(
      workspaceId: "w1", name: "Reading", avatarId: "a1", faceId: badId, faceBytes: 20)
  ]
  // Use the real AvatarPackageFolder validator (validateFace: nil).
  let watch = Companion(list: list, validateFace: nil)
  let unused = watch.folder.appending(path: "unused-face", directoryHint: .isDirectory)
  try FileManager.default.createDirectory(at: unused, withIntermediateDirectories: true)
  try Data("{}".utf8).write(to: unused.appending(path: "avatar.json"))
  try await watch.start()
  let meta = try WatchMessage.face(WatchFace(faceId: badId, avatarId: "a1", bytes: 20))
    .envelope(session: "s")
  let copy1 = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
  try Data(contentsOf: badUrl).write(to: copy1)
  watch.phone.onFile?(copy1, meta)
  // Unused face was pruned before install, and first failure asks once more.
  try await watch.eventually { !FileManager.default.fileExists(atPath: unused.path) }
  let copy2 = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
  try Data(contentsOf: badUrl).write(to: copy2)
  watch.phone.onFile?(copy2, meta)
  try await watch.eventually { watch.model.faceNotice != nil }
  #expect(watch.model.faceFolder == nil)
  watch.phone.sent = []
  watch.model.retryFace()
  #expect(watch.model.faceNotice == nil)
  try await watch.eventually {
    watch.phone.sent.contains(.faceRequest(WatchFaceRequest(faceId: badId)))
  }
}
