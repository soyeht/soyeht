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
  var hasWatchApp = true
  var failing = false
  var onReachabilityChange: (@MainActor () -> Void)?
  var onTransferFinished: (@MainActor (URL) -> Void)?
  var onDeactivate: (@MainActor () -> Void)?
  var onActivate: (@MainActor () -> Void)?
  var onWatchStateChange: (@MainActor () -> Void)?
  var receive: (@MainActor (WatchEnvelope) async -> WatchEnvelope?)?
  var sent: [WatchMessage] = []
  var published: [WatchMessage] = []
  var transferred: [(URL, WatchMessage)] = []
  var awake: [Bool] = []
  var outstandingFaceIds: Set<String> = []

  func send(_ envelope: WatchEnvelope) async throws -> WatchEnvelope? {
    if failing { throw WatchLinkError.failed }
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

@MainActor private var hostWorkspaces: [ObjectIdentifier: [WatchRelayWorkspace]] = [:]
@MainActor private var hostSessions: [ObjectIdentifier: [String: AvatarPaneSession]] = [:]

extension AvatarPaneFakeHost: WatchRelayHost {
  var engine: WatchEngineStatus { online ? .online : .offline }
  func avatarWorkspaces() -> [WatchRelayWorkspace] {
    hostWorkspaces[ObjectIdentifier(self)] ?? [
      WatchRelayWorkspace(
        workspaceId: "w", name: "Reading", avatarId: "a1", faceVersion: faceVersion)
    ]
  }
  func session(forWorkspace workspaceId: String) -> AvatarPaneSession? {
    if let mapped = hostSessions[ObjectIdentifier(self)] { return mapped[workspaceId] }
    return workspaceId == "w" ? avatarSession : nil
  }
  func permission(of paneId: String) -> PermissionRequest? { permission }
  func answerPermission(paneId: String, requestId: String, optionId: String) async throws {
    if let refusal { throw refusal }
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

private final class RelayFaces: WatchFaceSource, @unchecked Sendable {
  var folder: URL?
  init(folder: URL? = nil) { self.folder = folder }
  func faceFolder(for avatarId: String) -> URL? { folder }
}

private struct RelayRefused: LocalizedError {
  var errorDescription: String? { "The engine did not take it." }
}

@MainActor private final class Bench {
  let link = RelayLink()
  let host = AvatarPaneFakeHost()
  let voice = RelayVoice()
  let faces: RelayFaces
  let box = ClockBox()
  let relay: WatchRelay

  init(folder: URL? = nil, outstanding: Set<String> = []) {
    faces = RelayFaces(folder: folder)
    link.outstandingFaceIds = outstanding
    host.avatarSession = AvatarPaneSession(
      paneId: "p", workspaceId: "w", avatarId: "a1", host: host, stage: nil,
      preferences: scratchDefaults("watch-relay"), makeLoop: { fatalError("no voice on the phone") }
    )
    let box = box
    relay = WatchRelay(
      transport: link, host: host, faces: faces, speech: voice,
      now: { box.now }, sleep: { _ in try await Task.sleep(for: .seconds(3600)) },
      faceDirectory: FileManager.default.temporaryDirectory.appending(
        path: "relay-\(UUID().uuidString)"))
  }

  /// Waits in turns of the loop for `condition`, and fails when it does not come.
  func eventually(_ condition: @MainActor () -> Bool) async throws {
    try await waitUntil(condition)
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

  /// A watch that is served and whose words, `prompt`, the phone has accepted.
  static func withWordsTaken() async throws -> (bench: Bench, prompt: WatchPrompt) {
    let bench = Bench()
    _ = try await bench.hello()
    let prompt = WatchPrompt(workspaceId: "w", key: "k1", text: "Read chapter two")
    #expect(try await bench.ask(.prompt(prompt)) == .ack(.accepted))
    return (bench, prompt)
  }

  /// The pane's reply `id` now reads `text`.
  func say(_ text: String, id: String = "m1") {
    host.messages = host.messages.filter { $0.localId != id } + [transcriptMessage(id, text)]
  }
}

@MainActor private final class ClockBox { var now: Int64 = 1_000 }

/// A question of the agent with `options` answers named "Yes".
private func question(options: Int, presentation: PermissionPresentation? = nil)
  -> PermissionRequest
{
  PermissionRequest(
    requestId: "r1", paneId: "p", generation: 1, promptId: "x", title: "Run it?", detail: "",
    presentation: presentation,
    options: (0..<options).map {
      PermissionOption(optionId: "o\($0)", kind: .allow_once, name: "Yes")
    },
    expiresAt: "")
}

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
  let (bench, prompt) = try await Bench.withWordsTaken()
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

/// A phone in a turn whose two sentences were sent to the watch.
@MainActor private func speakingBench() async throws -> Bench {
  let bench = Bench()
  _ = try await bench.hello()
  bench.host.active = "prompt-1"
  bench.say(twoSentences)
  try await bench.eventually { bench.link.sentences.count == 2 }
  return bench
}

@MainActor @Test func stoppingCancelsTheTurnSilencesTheWatchAndDropsTheRestOfTheTurn() async throws
{
  let bench = try await speakingBench()
  #expect(try await bench.ask(.stop(WatchSelect(workspaceId: "w"))) == .ack(.accepted))
  #expect(bench.host.cancels == 1)
  try await bench.eventually {
    bench.link.sent.contains(.speechStop(WatchSpeechStop(upTo: 2)))
  }
  // What the cancelled turn says after that, under the same prompt, is shown and not said.
  let texts = bench.link.replies.count
  bench.say(twoSentences + " And a third sentence that is long.", id: "m2")
  try await bench.eventually { bench.link.replies.count > texts }
  try await Task.sleep(for: .milliseconds(100))
  #expect(bench.link.sentences.count == 2)
}

@MainActor @Test func stoppingAfterTheTurnEndedSilencesTheWatchAndCancelsNothing() async throws {
  let bench = Bench()
  _ = try await bench.hello()
  bench.say(twoSentences)
  try await bench.eventually { bench.link.sentences.count == 2 }
  #expect(try await bench.ask(.stop(WatchSelect(workspaceId: "w"))) == .ack(.accepted))
  try await bench.eventually {
    bench.link.sent.contains(.speechStop(WatchSpeechStop(upTo: 2)))
  }
  #expect(bench.host.cancels == 0, "a message that waits is not taken")
}

@MainActor @Test func stoppingBeforeTheTurnOfTheWatchsWordsTakesOutThoseWordsAlone() async throws {
  let (bench, _) = try await Bench.withWordsTaken()
  #expect(try await bench.ask(.stop(WatchSelect(workspaceId: "w"))) == .ack(.accepted))
  try await bench.eventually { bench.host.removed == ["sent-1"] }
  #expect(bench.host.cancels == 0)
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
    question(options: options, presentation: .init(fileChanges: [], previewOmitted: preview))
  }
  #expect(WatchRelay.ask(request(options: 2)) != nil)
  #expect(WatchRelay.ask(request(options: 5)) == nil)
  var arguments = request(options: 2)
  arguments.presentation = PermissionPresentation(
    targetPath: "/etc/hosts", toolArguments: [PermissionToolArgument(name: "mode", value: "w")],
    fileChanges: [], previewOmitted: false)
  // What the question names but its title does not goes into the detail the watch shows.
  #expect(WatchRelay.ask(arguments)?.detail == "/etc/hosts mode=w")
  arguments.presentation?.executionDetails = [String(repeating: "x", count: 400)]
  #expect(WatchRelay.ask(arguments) == nil)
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
  // A transfer that has not ended is not queued again; one that ended may be asked for again.
  bench.link.onTransferFinished?(bench.link.transferred[0].0)
  #expect(try await bench.ask(.faceRequest(WatchFaceRequest(faceId: faceId))) == .ack(.accepted))
  #expect(bench.link.transferred.count == 2)
  // A session that ended takes the queued transfers with it.
  bench.link.onDeactivate?()
  #expect(try await bench.ask(.faceRequest(WatchFaceRequest(faceId: faceId))) == .ack(.accepted))
  #expect(bench.link.transferred.count == 3)
  let unknown = WatchFaceRequest(faceId: String(repeating: "0", count: 64))
  #expect(try await bench.ask(.faceRequest(unknown)) == .ack(.refused("no_face")))
}

/// A folder with a face package of one file, and the id of its bundle.
private func faceFolder() throws -> (URL, String) {
  let folder = FileManager.default.temporaryDirectory.appending(
    path: "relay-face-\(UUID().uuidString)")
  try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
  try Data("{}".utf8).write(to: folder.appending(path: "avatar.json"))
  let packed = try WatchFaceBundle.pack([WatchFaceFile(path: "avatar.json", bytes: Data("{}".utf8))]
  )
  return (folder, WatchFaceBundle.id(of: packed))
}

@MainActor @Test func aTransferOfAnEarlierRunThatTheSystemStillHoldsIsNotQueuedAgain() async throws
{
  let (folder, faceId) = try faceFolder()
  defer { try? FileManager.default.removeItem(at: folder) }
  let bench = Bench(folder: folder, outstanding: [faceId])
  _ = try await bench.hello()
  #expect(try await bench.ask(.faceRequest(WatchFaceRequest(faceId: faceId))) == .ack(.accepted))
  #expect(bench.link.transferred.isEmpty)
  // When the system says it ended, the face may be sent again.
  bench.link.onTransferFinished?(folder.appending(path: "\(faceId).bundle"))
  #expect(try await bench.ask(.faceRequest(WatchFaceRequest(faceId: faceId))) == .ack(.accepted))
  #expect(bench.link.transferred.count == 1)
}

@MainActor @Test func aTransferTheSystemShowsOnlyOnceItsSessionIsActiveIsNotQueuedAgain()
  async throws
{
  let (folder, faceId) = try faceFolder()
  defer { try? FileManager.default.removeItem(at: folder) }
  // Before the session is active the system lists nothing; afterwards it lists the earlier run's.
  let bench = Bench(folder: folder)
  _ = try await bench.hello()
  bench.link.outstandingFaceIds = [faceId]
  bench.link.onActivate?()
  #expect(try await bench.ask(.faceRequest(WatchFaceRequest(faceId: faceId))) == .ack(.accepted))
  #expect(bench.link.transferred.isEmpty)
}

@MainActor @Test func aWatchThatIsSilentIsForgottenAndTheLinkNoLongerHeld() async throws {
  let bench = Bench()
  _ = try await bench.hello()
  bench.box.now += Int64(ClientPolicy.watchIdleMs) - 1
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

@MainActor @Test func aSentenceThatCannotBeSentFreesTheFlowInsteadOfStallingIt() async throws {
  let bench = Bench()
  _ = try await bench.hello()
  bench.link.failing = true
  bench.say(twoSentences)
  try await bench.eventually { bench.relay.peers["s1"]?.speech.pumping == false }
  #expect(bench.relay.peers["s1"]?.speech.unplayed.isEmpty == true)
  #expect(bench.relay.peers["s1"]?.speech.queue.isEmpty == true)
  // The link is back: the next reply is sent, and nothing stays owed for the lost one.
  bench.link.failing = false
  bench.say("A new reply that is long enough to say.", id: "m2")
  try await bench.eventually { !bench.link.sentences.isEmpty }
}

@MainActor @Test func aWatchThatJoinsOrComesBackIsGivenTheCurrentTextOfTheReply() async throws {
  let bench = Bench()
  bench.host.messages = [transcriptMessage("m1", twoSentences)]
  let welcome = try await bench.hello()
  // What the pane said before is history for the speech, and still the text the watch shows.
  #expect(welcome.reply?.text == twoSentences && welcome.reply?.final == true)
  try await Task.sleep(for: .milliseconds(60))
  #expect(bench.link.sentences.isEmpty)
  bench.link.sent = []
  bench.link.onReachabilityChange?()
  try await bench.eventually { bench.link.replies.last?.text == twoSentences }
  #expect(bench.link.states.last?.workspaceId == "w")
  // And a watch that picks the workspace is given the text the pane holds for it.
  bench.link.sent = []
  try await bench.ask(.select(WatchSelect(workspaceId: "w")), sequence: 1)
  try await bench.eventually { bench.link.replies.last?.text == twoSentences }
}

@MainActor @Test func aPromptKeyBelongsToTheWatchAndNotToItsSession() async throws {
  let bench = Bench()
  _ = try await bench.hello(session: "s1")
  let prompt = WatchPrompt(workspaceId: "w", key: "k1", text: "Read chapter two")
  #expect(try await bench.ask(.prompt(prompt), session: "s1") == .ack(.accepted))
  _ = try await bench.hello(session: "s2")
  #expect(try await bench.ask(.prompt(prompt), session: "s2") == .ack(.accepted))
  #expect(bench.host.submitted == ["Read chapter two"])
}

@MainActor @Test func aQuestionIsAnsweredOnceAndOnlyWhenTheWatchWasSentIt() async throws {
  let bench = Bench()
  _ = try await bench.hello()
  func request(_ options: Int) -> PermissionRequest { question(options: options) }
  // A question the watch could not be sent in full is not answered from it.
  bench.host.permission = request(5)
  let tooMany = WatchPermissionAnswer(workspaceId: "w", requestId: "r1", optionId: "o0")
  #expect(try await bench.ask(.permissionAnswer(tooMany)) == .ack(.refused("unknown_request")))
  bench.host.permission = request(2)
  let answer = WatchPermissionAnswer(workspaceId: "w", requestId: "r1", optionId: "o1")
  #expect(try await bench.ask(.permissionAnswer(answer)) == .ack(.accepted))
  bench.host.permission = nil
  #expect(try await bench.ask(.permissionAnswer(answer)) == .ack(.accepted))
  #expect(bench.host.answers == ["o1"])
  bench.host.online = false
  let other = WatchPermissionAnswer(workspaceId: "w", requestId: "r2", optionId: "o1")
  #expect(try await bench.ask(.permissionAnswer(other)) == .ack(.refused("engine_offline")))
}

@MainActor @Test func aPlayedSentenceFreesEverySentenceBelowItAndAMessageWakesTheClient()
  async throws
{
  var flow = WatchSpeechFlow()
  for text in ["one", "two"] { flow.enqueue(.init(workspaceId: "w", replyId: "m", text: text)) }
  _ = flow.reserve()
  _ = flow.reserve()
  flow.played(2)
  #expect(flow.unplayed.isEmpty)

  let bench = Bench()
  var woken = 0
  var idle = 0
  bench.relay.wake = { woken += 1 }
  bench.relay.onIdle = { idle += 1 }
  _ = try await bench.hello()
  try await bench.ask(.ping)
  #expect(woken == 2 && bench.relay.hasSessions)
  try await bench.ask(.bye)
  #expect(idle == 1 && !bench.relay.hasSessions)
}

@MainActor @Test func nothingIsMadeForAPhoneWithoutAWatchApp() async throws {
  let bench = Bench()
  bench.link.hasWatchApp = false
  await bench.relay.publishList()
  #expect(bench.link.published.isEmpty)
}

@MainActor @Test func aPaneWithAnotherConversationIsFollowedAgain() async throws {
  let bench = Bench()
  _ = try await bench.hello()
  let before = try #require(bench.relay.feeds["w"]?.session)
  bench.host.avatarSession = AvatarPaneSession(
    paneId: "p", workspaceId: "w", avatarId: "a2", host: bench.host, stage: nil,
    preferences: scratchDefaults("watch-relay-2"), makeLoop: { fatalError("no voice on the phone") }
  )
  bench.relay.refresh()
  #expect(bench.relay.feeds["w"]?.session !== before)
  #expect(bench.relay.feeds["w"]?.session === bench.host.avatarSession)
}

@MainActor @Test func aWatchAppInstalledLaterGetsTheListAndAnUnreachableWatchIsNotRenderedFor()
  async throws
{
  let bench = Bench()
  bench.link.hasWatchApp = false
  await bench.relay.publishList()
  #expect(bench.link.published.isEmpty)
  bench.link.hasWatchApp = true
  bench.link.onWatchStateChange?()
  try await bench.eventually { !bench.link.published.isEmpty }

  _ = try await bench.hello()
  bench.link.isReachable = false
  bench.say(twoSentences)
  try await Task.sleep(for: .milliseconds(100))
  #expect(bench.voice.spoken.isEmpty && bench.relay.peers["s1"]?.speech.unplayed.isEmpty == true)
}

@MainActor @Test func aWelcomeTooLargeForAMessageLosesItsListAndThenItsReply() async throws {
  let bench = Bench()
  let wide = "\u{0001}"
  let long = String(repeating: wide, count: ClientPolicy.watchIdChars - 3)
  let list = (0..<ClientPolicy.watchWorkspacesMax).map {
    WatchWorkspace(
      workspaceId: long + String($0),
      name: String(repeating: wide, count: ClientPolicy.watchNameChars),
      avatarId: long, faceId: String(repeating: "a", count: 64), faceBytes: 1)
  }
  let last = try #require(list.last?.workspaceId)
  let ask = WatchPermissionAsk(
    requestId: long,
    title: String(repeating: wide, count: ClientPolicy.watchAskTitleChars),
    detail: String(repeating: wide, count: ClientPolicy.watchAskDetailChars),
    options: (0..<ClientPolicy.watchAskOptionsMax).map {
      WatchPermissionOption(
        optionId: long + String($0), kind: "allow_once",
        name: String(repeating: wide, count: ClientPolicy.watchAskOptionChars))
    })
  let welcome = WatchWelcome(
    version: 1, codec: "wav", engine: .online, workspaces: list, selected: last,
    state: WatchState(
      workspaceId: last, working: true,
      notice: String(repeating: wide, count: ClientPolicy.watchNoticeChars), ask: ask),
    reply: WatchReply(
      workspaceId: last, replyId: long,
      text: String(repeating: wide, count: ClientPolicy.watchReplyChars), clipped: false,
      final: true))
  let session = UUID().uuidString
  let fits: (WatchWelcome) -> Bool = {
    do {
      _ = try WatchMessage.welcome($0).envelope(session: session).dictionary()
      return true
    } catch {
      return false
    }
  }
  #expect(!fits(welcome))
  let fitted = bench.relay.fitted(welcome, session: session)
  #expect(fits(fitted))
  #expect(fitted.more == true)
}

@MainActor @Test func aFailedPermissionAnswerPublishesItsNoticeToTheWatch() async throws {
  let bench = Bench()
  _ = try await bench.hello()
  bench.host.permission = question(options: 2)
  try await bench.eventually { bench.link.states.last?.ask?.requestId == "r1" }
  bench.host.refusal = RelayRefused()
  let answer = WatchPermissionAnswer(workspaceId: "w", requestId: "r1", optionId: "o0")
  #expect(try await bench.ask(.permissionAnswer(answer)) == .ack(.refused("refused")))
  try await bench.eventually {
    bench.link.states.last?.notice == "The engine did not take it."
  }
}

@MainActor @Test func aFaceThatArrivesOrChangesPublishesTheListToAnActiveWatch() async throws {
  let bench = Bench()
  _ = try await bench.hello()
  bench.link.sent = []
  let (folder, faceId) = try faceFolder()
  defer {
    // ignored: temporary test folder cleaned up on exit
    try? FileManager.default.removeItem(at: folder)
  }
  bench.faces.folder = folder
  bench.host.faceVersion += 1
  try await bench.eventually {
    bench.link.sent.contains {
      if case .workspaces(let list) = $0 { list.workspaces.first?.faceId == faceId } else { false }
    }
  }
}

@MainActor @Test func theLatestReplyAppearsOnceThePaneLoadsWithoutBeingSpoken() async throws {
  let bench = Bench()
  bench.host.onRefresh = {
    bench.host.messages = [transcriptMessage("m1", twoSentences)]
  }
  let welcome = try await bench.hello()
  #expect(welcome.reply == nil)
  try await bench.eventually { bench.link.replies.last?.text == twoSentences }
  try await Task.sleep(for: .milliseconds(60))
  #expect(bench.link.sentences.isEmpty)
}

@MainActor @Test func replyingStopsSpeechOnThePhoneWithoutCancellingTheTurn() async throws {
  let bench = try await speakingBench()
  let prompt = WatchPrompt(workspaceId: "w", key: "k1", text: "Next question")
  #expect(try await bench.ask(.prompt(prompt)) == .ack(.accepted))
  try await bench.eventually {
    bench.link.sent.contains(.speechStop(WatchSpeechStop(upTo: 2)))
  }
  #expect(bench.host.cancels == 0)
  #expect(bench.relay.peers["s1"]?.speech.unplayed.isEmpty == true)
}

@MainActor @Test func attachingAnotherClientResetsStateAndRefreshDropsClosedNotices() async throws {
  let bench = Bench()
  _ = try await bench.hello()
  bench.relay.notices = ["w": "still open", "gone": "was closed"]
  bench.relay.refresh()
  #expect(bench.relay.notices == ["w": "still open"])

  let first = EngineClient(socket: "/tmp/watch-relay-1.sock")
  let second = EngineClient(socket: "/tmp/watch-relay-2.sock")
  bench.relay.attach(first)
  _ = try await bench.hello()
  bench.relay.notices["w"] = "err"
  bench.relay.outcomes["watch-1/prompt"] = WatchRecent()
  bench.relay.outcomeScopes = ["watch-1/prompt"]
  bench.relay.lastSelected.store("w", for: "watch-1")
  bench.relay.lastStates["w"] = WatchState(workspaceId: "w", working: false)

  let armed = bench.relay.armed
  bench.relay.attach(first)
  #expect(bench.relay.armed == armed && bench.relay.peers.count == 1)
  #expect(bench.relay.notices["w"] == "err")
  #expect(bench.relay.lastSelected.value(for: "watch-1") == "w")

  bench.relay.attach(second)
  #expect(bench.relay.peers.values.allSatisfy { $0.selected == nil } && bench.relay.feeds.isEmpty)
  #expect(bench.relay.notices.isEmpty && bench.relay.outcomes.isEmpty)
  #expect(bench.relay.outcomeScopes.isEmpty && bench.relay.lastStates.isEmpty)
  #expect(bench.relay.lastSelected.value(for: "watch-1") == nil)
}

@MainActor @Test func aWelcomeThatIsTooLongKeepsTheSelectedWorkspace()
  async throws
{
  let bench = Bench()
  let key = ObjectIdentifier(bench.host)
  defer {
    hostWorkspaces[key] = nil
    hostSessions[key] = nil
  }
  let wide = "\u{0001}"
  let long = String(repeating: wide, count: ClientPolicy.watchIdChars - 3)
  let all = (0..<ClientPolicy.watchWorkspacesMax).map {
    WatchRelayWorkspace(
      workspaceId: long + String($0),
      name: String(repeating: wide, count: ClientPolicy.watchNameChars), avatarId: long)
  }
  hostWorkspaces[key] = all
  let listed = await bench.relay.makeList().workspaces
  let first = try #require(listed.first?.workspaceId)
  let last = try #require(listed.last?.workspaceId)
  #expect(first != last)
  func pane(_ id: String) -> AvatarPaneSession {
    AvatarPaneSession(
      paneId: "p", workspaceId: id, avatarId: long, host: bench.host, stage: nil,
      preferences: scratchDefaults("watch-trim-\(id)"),
      makeLoop: { fatalError("no voice on the phone") })
  }
  hostSessions[key] = [first: pane(first), last: pane(last)]
  bench.host.messages = [
    transcriptMessage("m1", String(repeating: "a", count: ClientPolicy.watchReplyChars))
  ]
  bench.relay.lastSelected.store(last, for: "watch-1")

  let welcome = try await bench.hello()
  #expect(welcome.selected == last && welcome.more == true && welcome.reply != nil)
  #expect(welcome.workspaces.last?.workspaceId == last)
  #expect(welcome.workspaces.count < listed.count)
  #expect(bench.relay.peers["s1"]?.selected == last && bench.relay.feeds[last] != nil)
}

@MainActor @Test func attachingAnotherClientKeepsPeersAndPushesTheNewWorkspaceList() async throws {
  let bench = try await speakingBench()
  bench.link.sent = []
  bench.relay.attach(EngineClient(socket: "/tmp/watch-relay-switch.sock"))
  #expect(bench.relay.peers["s1"]?.selected == nil && bench.relay.feeds.isEmpty)
  try await bench.eventually {
    bench.link.sent.contains(.speechStop(WatchSpeechStop(upTo: 2)))
  }
  try await bench.eventually {
    bench.link.sent.contains {
      if case .workspaces(let list) = $0 { list.workspaces.isEmpty } else { false }
    }
  }
}
