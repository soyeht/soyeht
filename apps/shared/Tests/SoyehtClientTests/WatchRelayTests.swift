import Foundation
import Observation
import SoyehtProtocol
import Testing

@testable import SoyehtClient
@testable import SoyehtVoice
@testable import SoyehtWatchRelay

/// The phone's side of the watch relay against fakes of its three seams (contract 21).
@MainActor private final class RelayLink: WatchTransport {
  var isReachable = true
  var receive: (@MainActor (WatchEnvelope) async -> WatchEnvelope?)?
  var sent: [WatchMessage] = []
  var published: [WatchMessage] = []
  var transferred: [(URL, WatchMessage)] = []
  var awake: [Bool] = []

  func send(_ envelope: WatchEnvelope) async throws -> WatchEnvelope? {
    sent.append(try WatchMessage(envelope: envelope))
    return nil
  }

  func publish(_ envelope: WatchEnvelope) {
    if let message = try? WatchMessage(envelope: envelope) { published.append(message) }
  }

  func transfer(file: URL, _ envelope: WatchEnvelope) {
    if let message = try? WatchMessage(envelope: envelope) { transferred.append((file, message)) }
  }

  func keepAwake(_ on: Bool) { awake.append(on) }

  var replies: [WatchReply] {
    sent.compactMap { if case .reply(let value) = $0 { value } else { nil } }
  }
  var sentences: [WatchSentence] {
    sent.compactMap { if case .sentence(let value) = $0 { value } else { nil } }
  }
  var chunks: [WatchSpeechChunk] {
    sent.compactMap { if case .speechChunk(let value) = $0 { value } else { nil } }
  }
  var states: [WatchState] {
    sent.compactMap { if case .state(let value) = $0 { value } else { nil } }
  }
}

extension AvatarPaneFakeHost: WatchRelayHost {
  var engine: WatchEngineStatus { online ? .online : .offline }
  func avatarWorkspaces() -> [WatchRelayWorkspace] {
    [WatchRelayWorkspace(workspaceId: "w", name: "Reading", avatarId: "a1")]
  }
  func session(forWorkspace workspaceId: String) -> AvatarPaneSession? {
    workspaceId == "w" ? avatarSession : nil
  }
  func permission(of paneId: String) -> PermissionRequest? { permission }
  func answerPermission(paneId: String, requestId: String, optionId: String) async throws {
    answers.append(optionId)
  }
}

@MainActor private final class RelayVoice: WatchSpeechSource {
  var spoken: [String] = []
  func speak(_ sentence: String, workspaceId: String) async throws -> SynthesizedSpeech {
    spoken.append(sentence)
    return SynthesizedSpeech(samples: [Float](repeating: 0.1, count: 20_000), sampleRate: 16_000)
  }
}

private struct RelayFaces: WatchFaceSource {
  var folder: URL?
  func faceFolder(for avatarId: String) -> URL? { folder }
}

private struct RelayRefused: LocalizedError {
  var errorDescription: String? { "The engine did not take it." }
}

@MainActor private final class Bench {
  let link = RelayLink()
  let host = AvatarPaneFakeHost()
  let voice = RelayVoice()
  let box = ClockBox()
  let relay: WatchRelay

  init(folder: URL? = nil) {
    host.avatarSession = AvatarPaneSession(
      paneId: "p", workspaceId: "w", avatarId: "a1", host: host, stage: nil,
      preferences: scratchDefaults("watch-relay"), makeLoop: { fatalError("no voice on the phone") }
    )
    let box = box
    relay = WatchRelay(
      transport: link, host: host, faces: RelayFaces(folder: folder), speech: voice,
      now: { box.now }, sleep: { _ in try await Task.sleep(for: .seconds(3600)) })
  }

  /// Waits in turns of the loop for `condition`, and fails when it does not come.
  func eventually(_ condition: @MainActor () -> Bool) async throws {
    for _ in 0..<2_000 where !condition() { try await Task.sleep(for: .milliseconds(5)) }
    #expect(condition())
  }

  func envelope(_ message: WatchMessage, session: String = "s1", sequence: Int? = nil)
    throws -> WatchEnvelope
  { try message.envelope(session: session, sequence: sequence) }

  /// Sends a message as the watch and returns the phone's answer.
  @discardableResult
  func ask(_ message: WatchMessage, session: String = "s1", sequence: Int? = nil) async throws
    -> WatchMessage
  {
    let answer = try await #require(
      await relay.handle(try envelope(message, session: session, sequence: sequence)))
    return try WatchMessage(envelope: answer)
  }

  func hello(session: String = "s1", watchId: String = "watch-1") async throws -> WatchWelcome {
    let answer = try await ask(
      .hello(WatchHello(watchId: watchId, version: 1, minVersion: 1, codecs: ["wav"])),
      session: session)
    guard case .welcome(let welcome) = answer else { throw RelayRefused() }
    // The pane is read when it begins to be followed: what it says before that is history.
    try await Task.sleep(for: .milliseconds(60))
    return welcome
  }

  /// The pane's reply `id` now reads `text`.
  func say(_ text: String, id: String = "m1") {
    host.messages = host.messages.filter { $0.localId != id } + [transcriptMessage(id, text)]
  }
}

@MainActor private final class ClockBox { var now = 1_000 }

private let twoSentences = "The first sentence is long enough. The second sentence is long too."

@MainActor @Test func aWatchThatSaysHelloIsWelcomedWithTheWorkspacesAndTheLinkIsKeptAwake()
  async throws
{
  let bench = Bench()
  let welcome = try await bench.hello()
  #expect(welcome.version == 1 && welcome.codec == "wav" && welcome.engine == .online)
  #expect(welcome.workspaces.map(\.workspaceId) == ["w"] && welcome.selected == "w")
  #expect(welcome.state == WatchState(workspaceId: "w", working: false))
  #expect(bench.link.awake == [true])
  // The list is also the application context, for a watch that starts before the phone answers.
  try await bench.eventually { !bench.link.published.isEmpty }
}

@MainActor @Test func aWatchOfAVersionThePhoneDoesNotSpeakIsToldSoAndAMessageOfNoSessionIsAsked()
  async throws
{
  let bench = Bench()
  let late = try await bench.ask(
    .hello(WatchHello(watchId: "x", version: 3, minVersion: 2, codecs: ["wav"])))
  #expect(late == .ack(WatchAck(ok: false, code: "unsupported_version", versions: [1])))
  let stranger = try await bench.ask(.ping, session: "unknown")
  #expect(stranger == .ack(.refused("hello_needed")))
  let another = try await bench.relay.handle(
    WatchEnvelope(kind: "wristRaise", session: "s1", fields: Data("{}".utf8)))
  #expect(try WatchMessage(envelope: #require(another)) == .ack(.refused("unknown_kind")))
}

@MainActor @Test func theWatchsWordsBecomeThePanesPromptOnceWhateverTheRepeats() async throws {
  let bench = Bench()
  _ = try await bench.hello()
  let prompt = WatchPrompt(workspaceId: "w", key: "k1", text: "Read chapter two")
  #expect(try await bench.ask(.prompt(prompt)) == .ack(.accepted))
  #expect(try await bench.ask(.prompt(prompt)) == .ack(.accepted))
  #expect(bench.host.submitted == ["Read chapter two"])

  bench.host.refusal = RelayRefused()
  let failing = WatchPrompt(workspaceId: "w", key: "k2", text: "Again")
  #expect(try await bench.ask(.prompt(failing)) == .ack(.refused("refused")))
  #expect(bench.host.submitted.count == 1)
  // A failed prompt is not remembered, so its repeat is tried; and the person is told why.
  bench.host.refusal = nil
  #expect(try await bench.ask(.prompt(failing)) == .ack(.accepted))
  #expect(bench.host.submitted == ["Read chapter two", "Again"])

  bench.host.online = false
  let offline = WatchPrompt(workspaceId: "w", key: "k3", text: "Hello")
  #expect(try await bench.ask(.prompt(offline)) == .ack(.refused("engine_offline")))
  #expect(
    try await bench.ask(.prompt(WatchPrompt(workspaceId: "nowhere", key: "k4", text: "Hi")))
      == .ack(.refused("unknown_workspace")))
}

@MainActor @Test func theAgentWorkingIsToldAsStateAndAReplyAsTextAndSentencesWithAudio()
  async throws
{
  let bench = Bench()
  _ = try await bench.hello()
  bench.host.active = "prompt-1"
  try await bench.eventually { bench.link.states.last?.working == true }

  bench.say(twoSentences)
  try await bench.eventually { bench.link.sentences.count == 2 }
  #expect(bench.link.replies.last?.text == twoSentences)
  let first = bench.link.sentences[0]
  #expect(first.n == 1 && first.text == "The first sentence is long enough.")
  let speech = try #require(first.speech)
  #expect(speech.bytes == 40_044 && speech.chunks == 2 && speech.codec == "wav")
  try await bench.eventually { bench.link.chunks.count >= 2 }
  let audio = bench.link.chunks.filter { $0.n == 1 }.sorted { $0.index < $1.index }
  #expect(audio.map(\.bytes.count) == [32_768, 7_276])
  #expect(
    try WaveAudio.decode(audio.reduce(into: Data()) { $0.append($1.bytes) }).samples.count == 20_000
  )
}

@MainActor @Test func theWatchHasRoomForTwoSentencesAheadAndAsksForMoreByPlayingThem() async throws
{
  let bench = Bench()
  _ = try await bench.hello()
  bench.say(
    "The first sentence is long enough. The second sentence is long too. The third sentence is long as well."
  )
  try await bench.eventually { bench.link.sentences.count == 2 }
  try await Task.sleep(for: .milliseconds(100))
  #expect(bench.link.sentences.count == 2)
  try await bench.ask(.speechPlayed(WatchSpeechPlayed(n: 1)))
  try await bench.eventually { bench.link.sentences.count == 3 }
  #expect(bench.link.sentences.map(\.n) == [1, 2, 3])
}

@MainActor @Test func stoppingCancelsTheTurnSilencesTheWatchAndDropsTheRestOfTheTurn() async throws
{
  let bench = Bench()
  _ = try await bench.hello()
  bench.host.active = "prompt-1"
  bench.say(twoSentences)
  try await bench.eventually { bench.link.sentences.count == 2 }
  #expect(try await bench.ask(.stop(WatchSelect(workspaceId: "w"))) == .ack(.accepted))
  #expect(bench.host.cancels == 1)
  try await bench.eventually {
    bench.link.sent.contains(.speechStop(WatchSpeechStop(upTo: 2)))
  }
  // What the cancelled turn says after that, under the same prompt, is neither shown nor said.
  let texts = bench.link.replies.count
  bench.say(twoSentences + " And a third sentence that is long.", id: "m2")
  try await Task.sleep(for: .milliseconds(100))
  #expect(bench.link.replies.count == texts && bench.link.sentences.count == 2)
}

@MainActor @Test func aQuestionOfTheAgentGoesToTheWatchAndItsAnswerToTheEngine() async throws {
  let bench = Bench()
  _ = try await bench.hello()
  bench.host.permission = PermissionRequest(
    requestId: "r1", paneId: "p", generation: 1, promptId: "x", title: "Run npm test?",
    detail: "In the project folder",
    options: [
      PermissionOption(optionId: "o1", kind: .allow_once, name: "Yes"),
      PermissionOption(optionId: "o2", kind: .reject_once, name: "No"),
    ], expiresAt: "2026-12-09T10:00:00Z")
  try await bench.eventually { bench.link.states.last?.ask?.requestId == "r1" }
  #expect(bench.link.states.last?.ask?.options.map(\.name) == ["Yes", "No"])
  let wrong = WatchPermissionAnswer(workspaceId: "w", requestId: "old", optionId: "o1")
  #expect(try await bench.ask(.permissionAnswer(wrong)) == .ack(.refused("unknown_request")))
  let answer = WatchPermissionAnswer(workspaceId: "w", requestId: "r1", optionId: "o1")
  #expect(try await bench.ask(.permissionAnswer(answer)) == .ack(.accepted))
  #expect(bench.host.answers == ["o1"])
}

@MainActor @Test func aQuestionTheWatchCannotShowInFullIsLeftToThePhone() {
  func request(options: Int, preview: Bool = false) -> PermissionRequest {
    PermissionRequest(
      requestId: "r", paneId: "p", generation: 1, promptId: "x", title: "Edit files?", detail: "",
      presentation: PermissionPresentation(fileChanges: [], previewOmitted: preview),
      options: (0..<options).map {
        PermissionOption(optionId: "o\($0)", kind: .allow_once, name: "Yes")
      },
      expiresAt: "")
  }
  #expect(WatchRelay.ask(request(options: 2)) != nil)
  #expect(WatchRelay.ask(request(options: 5)) == nil)
  #expect(WatchRelay.ask(request(options: 2, preview: true)) == nil)
}

@MainActor @Test func theFacePackageIsOfferedByItsHashAndSentOnRequestOnce() async throws {
  let folder = FileManager.default.temporaryDirectory.appending(
    path: "relay-face-\(UUID().uuidString)")
  try FileManager.default.createDirectory(
    at: folder.appending(path: "frames"), withIntermediateDirectories: true)
  try Data("{}".utf8).write(to: folder.appending(path: "avatar.json"))
  try Data([1, 2, 3]).write(to: folder.appending(path: "frames/blink.png"))
  defer { try? FileManager.default.removeItem(at: folder) }
  let bench = Bench(folder: folder)
  let welcome = try await bench.hello()
  let packed = try WatchFaceBundle.pack([
    WatchFaceFile(path: "avatar.json", bytes: Data("{}".utf8)),
    WatchFaceFile(path: "frames/blink.png", bytes: Data([1, 2, 3])),
  ])
  let faceId = try #require(welcome.workspaces.first?.faceId)
  #expect(faceId == WatchFaceBundle.id(of: packed))
  #expect(welcome.workspaces.first?.faceBytes == packed.count)

  #expect(try await bench.ask(.faceRequest(WatchFaceRequest(faceId: faceId))) == .ack(.accepted))
  #expect(try await bench.ask(.faceRequest(WatchFaceRequest(faceId: faceId))) == .ack(.accepted))
  #expect(bench.link.transferred.count == 1)
  #expect(try Data(contentsOf: bench.link.transferred[0].0) == packed)
  #expect(
    bench.link.transferred[0].1
      == .face(WatchFace(faceId: faceId, avatarId: "a1", bytes: packed.count)))
  let unknown = WatchFaceRequest(faceId: String(repeating: "0", count: 64))
  #expect(try await bench.ask(.faceRequest(unknown)) == .ack(.refused("no_face")))
}

@MainActor @Test func aWatchThatIsSilentIsForgottenAndTheLinkNoLongerHeld() async throws {
  let bench = Bench()
  _ = try await bench.hello()
  bench.box.now += ClientPolicy.watchIdleMs - 1
  bench.relay.sweep()
  #expect(bench.relay.peers.count == 1)
  bench.box.now += 1
  bench.relay.sweep()
  #expect(bench.relay.peers.isEmpty && bench.link.awake == [true, false])
  #expect(try await bench.ask(.ping) == .ack(.refused("hello_needed")))
}

@MainActor @Test
func speechGoesToTheWatchThatSpokeLastAndAnotherSessionOfTheSameWatchReplacesTheFirst() async throws
{
  let bench = Bench()
  _ = try await bench.hello(session: "s1", watchId: "watch-1")
  bench.box.now += 10
  _ = try await bench.hello(session: "s2", watchId: "watch-2")
  bench.box.now += 10
  try await bench.ask(.ping, session: "s1")
  bench.say(twoSentences)
  try await bench.eventually { !bench.link.sentences.isEmpty }
  #expect(bench.relay.peers["s1"]?.speech.lastN == 2 && bench.relay.peers["s2"]?.speech.lastN == 0)
  _ = try await bench.hello(session: "s3", watchId: "watch-1")
  #expect(Set(bench.relay.peers.keys) == ["s2", "s3"])
}
