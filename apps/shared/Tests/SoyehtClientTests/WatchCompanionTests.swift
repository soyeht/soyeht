import Foundation
import Testing

@testable import SoyehtClient
@testable import SoyehtVoice
@testable import SoyehtWatchRelay

/// The watch app's side of the relay against a fake phone, a fake speaker and a folder of its own
/// (contract 21): the words and the faces come from the contract, the time from the test.
@MainActor private final class FakePhone: WatchPhoneLink {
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

  func send(_ envelope: WatchEnvelope) async throws -> WatchEnvelope? {
    guard isReachable else { throw WatchLinkError.unreachable }
    session = envelope.session
    let message = try WatchMessage(envelope: envelope, versions: 1...Int.max)
    sent.append(message)
    return try answer(message).map { try $0.envelope(session: envelope.session) }
  }

  /// The phone says something to the watch.
  func say(_ message: WatchMessage) async throws {
    sequence += 1
    let order = message.orderKey != nil ? sequence : nil
    _ = await receive?(try message.envelope(session: session, sequence: order))
  }

  var played: [Int] {
    sent.compactMap { if case .speechPlayed(let value) = $0 { value.n } else { nil } }
  }
}

@MainActor private final class FakeSpeaker: WatchSpeechPlayer {
  var heard: [Data] = []
  var stops = 0
  var position = 0.0
  var level: Float = 0
  func play(_ wav: Data) async -> Bool {
    heard.append(wav)
    return true
  }
  func stop() { stops += 1 }
}

private let welcomeList = [
  WatchWorkspace(workspaceId: "w1", name: "Reading", avatarId: "a1"),
  WatchWorkspace(workspaceId: "w2", name: "Money", avatarId: "a2"),
]

@MainActor private final class Companion {
  let phone = FakePhone()
  let speaker = FakeSpeaker()
  let folder = FileManager.default.temporaryDirectory.appending(path: "watch-\(UUID().uuidString)")
  let model: WatchCompanion

  init(state: WatchState? = nil, engine: WatchEngineStatus = .online) {
    let phone = phone
    phone.answer = { message in
      switch message {
      case .hello:
        .welcome(
          WatchWelcome(
            version: 1, codec: "wav", engine: engine, workspaces: welcomeList, selected: "w1",
            state: state ?? WatchState(workspaceId: "w1", working: false)))
      case .select(let value): .state(WatchState(workspaceId: value.workspaceId, working: false))
      default: .ack(.accepted)
      }
    }
    model = WatchCompanion(
      link: phone, player: speaker, installer: WatchFaceInstaller(directory: folder),
      watchId: "watch-1", now: { 1_000 }, sleep: { _ in try await Task.sleep(for: .seconds(3600)) })
  }

  func eventually(_ condition: @MainActor () -> Bool) async throws {
    try await waitUntil(condition)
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
  watch.phone.answer = { _ in .ack(.accepted) }
  await watch.model.resend()
  #expect(watch.model.unsent == nil)
  let keys = watch.phone.sent.compactMap { message -> String? in
    if case .prompt(let value) = message { value.key } else { nil }
  }
  #expect(keys.count == 2 && keys[0] == keys[1])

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

@MainActor @Test func stoppingSilencesTheWatchAndTellsThePhone() async throws {
  let watch = Companion()
  try await watch.start()
  try await watch.phone.say(
    .sentence(
      WatchSentence(
        workspaceId: "w1", replyId: "m", n: 1, text: "One.",
        speech: WatchSpeech(codec: "wav", sampleRate: 16_000, bytes: 40_000, chunks: 2))))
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

private func bundle(_ files: [WatchFaceFile]) throws -> (URL, String) {
  let packed = try WatchFaceBundle.pack(files)
  let url = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
  try packed.write(to: url)
  return (url, WatchFaceBundle.id(of: packed))
}

@Test func aFacePackageIsCheckedAndUnpackedInsideItsFolderOnly() throws {
  let installer = WatchFaceInstaller(
    directory: FileManager.default.temporaryDirectory.appending(path: "faces-\(UUID().uuidString)"))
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
  let packed = try WatchFaceBundle.pack([WatchFaceFile(path: "avatar.json", bytes: Data("{}".utf8))]
  )
  let faceId = WatchFaceBundle.id(of: packed)
  let watch = Companion()
  let list = [
    WatchWorkspace(
      workspaceId: "w1", name: "Reading", avatarId: "a1", faceId: faceId, faceBytes: packed.count)
  ]
  watch.phone.receivedContext = try WatchMessage.workspaces(
    WatchWorkspaceList(engine: .online, workspaces: list)
  )
  .envelope(session: "context")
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
