import Foundation
import Testing
import os

@testable import SoyehtClient
@testable import SoyehtVoice

private let sentence = SynthesizedSpeech(samples: [0, 0, 0, 0], sampleRate: 8_000)

/// `play` on a task of its own: whether the speech has started, and whether `play` has returned: a
/// test waits for that before it takes the outcome, so a speech that never ends fails the test
/// instead of hanging the run.
@MainActor private final class Speaking {
  private(set) var started = 0
  private(set) var returned = false
  private var task: Task<Void, any Error>?

  init(on session: VoiceAudioSession) {
    task = Task {
      defer { returned = true }
      try await session.play(sentence) { self.started += 1 }
    }
  }

  func cancel() { task?.cancel() }

  func outcome() async throws {
    try #require(await settle { returned })
    try await task?.value
  }
}

/// The start of a conversation on a task of its own, as `Speaking` is for a speech.
@MainActor private final class Opening {
  private(set) var returned = false
  private var task: Task<Void, any Error>?

  init(_ session: VoiceAudioSession) {
    task = Task {
      defer { returned = true }
      try await session.start { _ in }
    }
  }

  func outcome() async throws {
    try #require(await settle { returned })
    try await task?.value
  }
}

/// A session, and how many speeches given to it are over, whatever became of them.
@MainActor private final class CountedAudio: VoiceAudio {
  private let session: VoiceAudioSession
  private(set) var over = 0

  init(_ session: VoiceAudioSession) { self.session = session }

  var onFailure: (@MainActor (String) -> Void)? {
    get { session.onFailure }
    set { session.onFailure = newValue }
  }
  var foreignCaptureActive: Bool { session.foreignCaptureActive }
  var foreignLeftAt: Int { session.foreignLeftAt }
  var playbackPosition: Double { session.playbackPosition }

  func start(onSamples: @escaping @Sendable ([Float]) -> Void) async throws {
    try await session.start(onSamples: onSamples)
  }
  func startPlayback() throws { try session.startPlayback() }
  func stop() { session.stop() }
  func listening(from milliseconds: Int, _ start: () throws -> Void) rethrows {
    try session.listening(from: milliseconds, start)
  }
  func play(_ speech: SynthesizedSpeech, started: @escaping @MainActor () -> Void) async throws {
    defer { over += 1 }
    try await session.play(speech, started: started)
  }
  func stopPlayback() { session.stopPlayback() }
}

/// A session on a line, a deadline and players of the test.
@MainActor private struct Bench {
  let deadline = ManualDeadline()
  let line: SystemAudioLine
  let players: Supply<FakeSpeechPlayer>
  let engines: Supply<FakeAudioEngine>
  let session: VoiceAudioSession
  let audio: CountedAudio

  init(
    _ first: FakeSpeechPlayer = FakeSpeechPlayer(), then second: FakeSpeechPlayer? = nil,
    engines: Supply<FakeAudioEngine> = Supply(FakeAudioEngine()),
    speakerNotifications: [Notification.Name] = []
  ) {
    let deadline = deadline
    let players = Supply(first, second ?? first)
    line = SystemAudioLine { try await deadline.wait($0) }
    self.players = players
    self.engines = engines
    session = VoiceAudioSession(
      speakerNotifications: speakerNotifications, line: line, makePlayer: { _ in players.next() },
      makeEngine: { engines.next() })
    audio = CountedAudio(session)
  }

  /// The system has a call it does not let go of, and its deadline runs.
  func isHeld(at gate: AudioGate) async throws {
    try await waitUntil { gate.entered == 1 && deadline.armed == 1 }
  }

  /// Everything the session asked of the system is over.
  func idle() async throws { try await waitUntil { line.isIdle } }

  func dictation(_ supply: Supply<FakeAudioEngine>) -> (MicrophoneCapture, CaptureEnded, Tally) {
    let capture = MicrophoneCapture(line: line) { supply.next() }
    let (ended, heard) = (CaptureEnded(capture), Tally())
    capture.start { _ in heard.add() }
    return (capture, ended, heard)
  }

  /// A use of the line, with no session over it.
  func use(_ player: FakeSpeechPlayer) -> SystemAudioUse<FakeSpeechPlayer> {
    SystemAudioUse(
      on: line, orThrow: VoiceAudioError.noOutput, make: { player },
      start: { player, _ in _ = player.play { _ in } }, stop: { $0.stop() })
  }
}

/// The main actor does other work now: it is not what waits for the system.
@MainActor private func mainActorRuns() async {
  let done = Tally()
  for _ in 0..<20 { await Task { @MainActor in _ = done.add() }.value }
  #expect(done.count == 20)
}

@MainActor @Test(.systemAudio)
func theSpeakerAlonePlaysAndItsPositionAdvancesWithNoAudioEngine() async throws {
  let player = FakeSpeechPlayer()
  let bench = Bench(player)
  let session = bench.session
  try session.startPlayback()
  #expect(!session.engineIsRunning)
  #expect(!session.foreignCaptureActive)
  let speaking = Speaking(on: session)
  try await waitUntil { speaking.started == 1 }
  player.moveTo(0.5)
  #expect(session.playbackPosition == 0.5)
  player.moveTo(1.25)
  #expect(session.playbackPosition == 1.25)
  #expect(!session.engineIsRunning)
  session.stopPlayback()
  #expect(session.playbackPosition == 0)
  try await speaking.outcome()
  try await waitUntil { !player.isPlaying }
  session.stop()
  await #expect(throws: VoiceAudioError.notRunning) { try await Speaking(on: session).outcome() }
  #expect(player.plays == 1 && bench.engines.taken == 0)
}

@MainActor @Test(.systemAudio) func aSpeechHeardToItsEndLetsTheNextOnePlay() async throws {
  let (first, second) = (FakeSpeechPlayer(), FakeSpeechPlayer())
  let bench = Bench(first, then: second)
  try bench.session.startPlayback()
  for player in [first, second] {
    let speaking = Speaking(on: bench.session)
    try await waitUntil { speaking.started == 1 }
    player.reachEnd()
    try await speaking.outcome()
  }
  #expect(first.plays == 1 && second.plays == 1)
}

@MainActor @Test(.systemAudio)
func anInterruptionOfTheAudioEndsTheSpeechAndTellsTheLoop() async throws {
  // The audio session's notifications are iOS's: this one stands in for them.
  let interruption = Notification.Name("test.audio.interruption")
  let player = FakeSpeechPlayer()
  let session = Bench(player, speakerNotifications: [interruption]).session
  var told: [String] = []
  session.onFailure = { told.append($0) }
  try session.startPlayback()
  let speaking = Speaking(on: session)
  try await waitUntil { speaking.started == 1 }
  player.moveTo(0.5)
  NotificationCenter.default.post(name: interruption, object: nil)
  // The player is paused by the system and tells its delegate nothing: the speech still ends.
  try await speaking.outcome()
  #expect(told.count == 1)
  try await waitUntil { !player.isPlaying }
  #expect(session.playbackPosition == 0)
}

@MainActor @Test(.systemAudio)
func aPlayerThatCannotStartIsAnErrorAndNotASentencePlayedInNoTime() async throws {
  let session = Bench(FakeSpeechPlayer(startable: false)).session
  try session.startPlayback()
  let speaking = Speaking(on: session)
  await #expect(throws: VoiceAudioError.noOutput) { try await speaking.outcome() }
  #expect(speaking.started == 0)
  #expect(session.playbackPosition == 0)
}

// MARK: - The system holds a start

enum HeldCall: CaseIterable { case prepare, play }

@MainActor private func heldPlayer(_ call: HeldCall, _ gate: AudioGate) -> FakeSpeechPlayer {
  switch call {
  case .prepare: FakeSpeechPlayer(preparing: gate)
  case .play: FakeSpeechPlayer(starting: gate)
  }
}

@MainActor @Test(.systemAudio, arguments: HeldCall.allCases)
func aHeldStartLeavesTheMainActorFreeIsGivenUpAndPlaysNothingWhenItComesBack(_ call: HeldCall)
  async throws
{
  let gate = AudioGate()
  let (held, next) = (heldPlayer(call, gate), FakeSpeechPlayer())
  held.moveTo(3)
  let bench = Bench(held, then: next)
  try bench.session.startPlayback()
  let speaking = Speaking(on: bench.session)
  try await bench.isHeld(at: gate)
  await mainActorRuns()
  // Nothing says that it speaks, and its clock is not read.
  #expect(speaking.started == 0 && !speaking.returned)
  #expect(bench.session.playbackPosition == 0)

  bench.deadline.pass()
  await #expect(throws: VoiceAudioError.noOutput) { try await speaking.outcome() }
  #expect(bench.line.isHeld)

  gate.letGo()
  try await waitUntil { !bench.line.isHeld }
  #expect(held.stops == 1 && !held.isPlaying)
  #expect(held.plays == (call == .prepare ? 0 : 1))
  #expect(speaking.started == 0)

  // The system let go: the voice is back with no new session.
  let later = Speaking(on: bench.session)
  try await waitUntil { later.started == 1 }
  #expect(next.isPlaying)
  bench.session.stopPlayback()
  try await later.outcome()
}

@MainActor @Test(.systemAudio)
func sentencesDuringAHeldStartFailAtOnceAndNothingPilesUp() async throws {
  let gate = AudioGate()
  let bench = Bench(FakeSpeechPlayer(starting: gate), then: FakeSpeechPlayer())
  try bench.session.startPlayback()
  let first = Speaking(on: bench.session)
  try await bench.isHeld(at: gate)
  bench.deadline.pass()
  await #expect(throws: VoiceAudioError.noOutput) { try await first.outcome() }

  // The deadline is never passed for these: they end because the system still has the first.
  for _ in 0..<30 {
    await #expect(throws: VoiceAudioError.noOutput) {
      try await Speaking(on: bench.session).outcome()
    }
  }
  #expect(bench.players.taken == 1)
  #expect(bench.deadline.armed == 1)
  #expect(bench.line.waitingCalls == 0)
  gate.letGo()
  try await bench.idle()
}

@MainActor @Test(.systemAudio)
func stoppingDuringAHeldStartReturnsAtOnceAndLeavesOneInTheLine() async throws {
  let gate = AudioGate()
  let held = FakeSpeechPlayer(starting: gate)
  let bench = Bench(held, then: FakeSpeechPlayer())
  try bench.session.startPlayback()
  let first = Speaking(on: bench.session)
  try await waitUntil { gate.entered == 1 }
  bench.session.stopPlayback()
  // It was stopped, not refused: that is no error.
  try await first.outcome()
  #expect(first.started == 0)

  // The deadline has not passed, so what comes next waits, one at a time: a stop takes it out.
  for _ in 0..<30 {
    let speaking = Speaking(on: bench.session)
    try await waitUntil { bench.line.waitingCalls == 1 }
    bench.session.stopPlayback()
    #expect(bench.line.waitingCalls == 0)
    try await speaking.outcome()
  }
  #expect(bench.players.taken == 1)

  // The one that waits when the system lets go is played.
  let last = Speaking(on: bench.session)
  try await waitUntil { bench.line.waitingCalls == 1 }
  gate.letGo()
  try await waitUntil { last.started == 1 }
  #expect(held.stops == 1 && !held.isPlaying)
  bench.session.stop()
  try await last.outcome()
}

@MainActor @Test(.systemAudio)
func aSpeechWhoseTaskIsCancelledDuringAHeldStartIsNeverStarted() async throws {
  let gate = AudioGate()
  let held = FakeSpeechPlayer(starting: gate)
  let bench = Bench(held)
  try bench.session.startPlayback()
  let speaking = Speaking(on: bench.session)
  try await waitUntil { gate.entered == 1 }
  speaking.cancel()
  try await speaking.outcome()
  gate.letGo()
  try await bench.idle()
  #expect(speaking.started == 0 && held.stops == 1)
}

@MainActor @Test(.systemAudio, arguments: [false, true])
func whatWasStartedIsStoppedOnceWhenItsUseIsDropped(closedFirst: Bool) async throws {
  let bench = Bench()
  let player = FakeSpeechPlayer()
  let last = OSAllocatedUnfairLock<SystemAudioUse<FakeSpeechPlayer>?>(
    initialState: bench.use(player))
  weak var dropped = last.withLock { $0 }
  try await dropped?.opened()
  try await bench.idle()
  #expect(player.isPlaying && player.stops == 0)
  if closedFirst { dropped?.close() }
  // The last reference goes on a thread that is not the main one.
  await Task.detached { last.withLock { $0 = nil } }.value
  try await waitUntil { dropped == nil }
  try await waitUntil { player.stops > 0 }
  try await bench.idle()
  #expect(player.stops == 1 && !player.isPlaying)
}

@MainActor @Test(.systemAudio) func aStartThatIsRefusedAsksTheSystemForNothing() async throws {
  let gate = AudioGate()
  let bench = Bench()
  let first = bench.use(FakeSpeechPlayer(starting: gate))
  #expect(first.wasAsked)
  try await bench.isHeld(at: gate)
  bench.deadline.pass()
  await first.settled()
  // What an iPhone's dictation reads before it gives the audio session back.
  #expect(first.wasAsked && !bench.use(FakeSpeechPlayer()).wasAsked)
  gate.letGo()
  try await bench.idle()
}

// MARK: - The loop and the face

private let threeSentences = "Good morning, how are you? The tests are done. All of them passed."

/// A loop that reads replies aloud on a bench.
@MainActor private func readingLoop(_ bench: Bench) throws -> VoiceLoopController {
  let loop = VoiceLoopController(
    audio: bench.audio, recognizer: { LoopFakeRecognizer() }, synthesizer: FakeVoice(),
    activity: ScriptedActivity())
  try loop.startSpeaking()
  return loop
}

@MainActor @Test(.systemAudio)
func aReplyDuringAHeldStartIsNeverShownSpokenAndTheNextOneIsHeard() async throws {
  let gate = AudioGate()
  let (held, next) = (FakeSpeechPlayer(starting: gate), FakeSpeechPlayer())
  let bench = Bench(held, then: next)
  let loop = try readingLoop(bench)
  loop.replyUpdated(threeSentences, final: true, id: "m1")
  try await bench.isHeld(at: gate)
  #expect(loop.state != .speaking)
  #expect(loop.currentSpeech == nil && loop.currentSentence == nil)
  #expect(loop.playbackPosition == 0 && loop.outputLevel == 0)

  bench.deadline.pass()
  try await waitUntil { loop.failure != nil }
  #expect(loop.failure == "There is no speaker to play the voice on.")
  // The sentences after it are over at once, and the loop goes on.
  try await waitUntil { bench.audio.over == 3 }
  #expect(loop.state != .speaking && loop.phase == .waiting)
  #expect(bench.players.taken == 1)

  gate.letGo()
  try await bench.idle()
  loop.replyUpdated("Here is the next answer.", final: true, id: "m2")
  try await waitUntil { loop.state == .speaking }
  #expect(loop.currentSentence == "Here is the next answer.")
  #expect(next.isPlaying)
  // The speaker is back, so nothing says that there is none.
  #expect(loop.failure == nil)
  loop.stop()
}

@MainActor @Test(.systemAudio) func theLoopStopsAtOnceDuringAHeldStart() async throws {
  let gate = AudioGate()
  let held = FakeSpeechPlayer(starting: gate)
  let bench = Bench(held)
  let loop = try readingLoop(bench)
  var cancelled = 0
  loop.onCancelReply = { cancelled += 1 }
  loop.replyUpdated("Good morning, how are you?", final: true, id: "m1")
  try await waitUntil { gate.entered == 1 }
  // A click on the face: the sentence is dropped though it was never heard.
  loop.interrupt()
  #expect(cancelled == 1 && loop.state != .speaking)
  loop.stop()
  #expect(loop.phase == .off)
  gate.letGo()
  try await bench.idle()
  #expect(held.stops == 1 && !held.isPlaying)
  #expect(loop.failure == nil)
}

@MainActor @Test(.systemAudio)
func aSentenceWhoseEndIsNeverToldDoesNotKeepTheNextOneWaiting() async throws {
  let (silent, next) = (FakeSpeechPlayer(), FakeSpeechPlayer())
  let bench = Bench(silent, then: next)
  let loop = try readingLoop(bench)
  loop.replyUpdated("Good morning, how are you? The tests are done.", final: true, id: "m1")
  // The clock of its start, then that of its end.
  try await waitUntil { silent.isPlaying && bench.deadline.armed == 2 }
  #expect(
    bench.deadline.asked == [
      SystemAudioLine.startDeadline, .seconds(silent.duration) + SystemAudioLine.startDeadline,
    ])
  bench.deadline.pass()
  try await waitUntil { next.isPlaying }
  #expect(silent.stops == 1 && loop.failure == nil)
  loop.stop()
}

@MainActor @Test func aSentenceTheSystemStartsWhileThePersonTalksGivesWayAndIsHeardLater()
  async throws
{
  let (audio, activity, recognizer) = (FakeAudio(), ScriptedActivity(), LoopFakeRecognizer())
  let loop = VoiceLoopController(
    audio: audio, recognizer: { recognizer }, synthesizer: FakeVoice(), activity: activity,
    options: .onFakeAudio)
  func hear(_ frames: Int, level: Double) async {
    activity.level = level
    await loop.feed([Float](repeating: 0, count: frames * VoiceFrames.size))
  }
  try await loop.start()
  audio.holdsStart = true
  loop.replyUpdated("Good morning, how are you?", final: true, id: "m1")
  try await waitUntil { audio.heldStart != nil }
  await hear(8, level: 0.9)
  #expect(loop.phase == .hearing && audio.stoppedPlayback == 0)

  // The system starts it now, over the person: it is cut and never shown as spoken.
  audio.holdsStart = false
  audio.heldStart?.resume()
  try await waitUntil { audio.stoppedPlayback == 1 }
  #expect(loop.phase == .hearing && loop.state == .listening)
  #expect(loop.currentSentence == nil && loop.currentSpeech == nil)

  // It was not lost: it is heard when the person has finished.
  recognizer.onEvent?(.partial("hello"))
  await hear(11, level: 0.1)
  try await waitUntil { loop.phase == .finalizing }
  recognizer.onEvent?(.final("hello"))
  try await waitUntil { loop.state == .speaking }
  #expect(audio.played.count == 2 && audio.played.first == audio.played.last)
  #expect(loop.currentSentence == "Good morning, how are you?")
  loop.stop()
}

/// How many times what the loop says of its failures has changed.
@MainActor private final class FailureLog {
  private let loop: VoiceLoopController
  private(set) var changes = 0

  init(_ loop: VoiceLoopController) {
    self.loop = loop
    watch()
  }

  private func watch() {
    withObservationTracking {
      _ = loop.failure
    } onChange: { [weak self] in
      Task { @MainActor in
        self?.changes += 1
        self?.watch()
      }
    }
  }
}

@MainActor @Test(.systemAudio) func theLoopSaysOnceThatThereIsNoSpeaker() async throws {
  let bench = Bench(FakeSpeechPlayer(startable: false))
  let loop = try readingLoop(bench)
  let log = FailureLog(loop)
  loop.replyUpdated(threeSentences, final: true, id: "m1")
  try await waitUntil { bench.audio.over == 3 && log.changes > 0 }
  await mainActorRuns()
  #expect(log.changes == 1)
  #expect(loop.failure == "There is no speaker to play the voice on.")
  loop.stop()
}

// MARK: - The conversation and the microphone

/// A conversation whose start the system holds, and a dictation with an engine of its own.
@MainActor private struct Both {
  let gate = AudioGate()
  let own = FakeAudioEngine()
  let conversation: FakeAudioEngine
  let bench: Bench
  let capture: MicrophoneCapture

  init() {
    let own = own
    conversation = FakeAudioEngine(starting: gate)
    bench = Bench(engines: Supply(conversation))
    capture = MicrophoneCapture(line: bench.line) { own }
  }
}

/// What a capture says of its microphone, once it does.
@MainActor private final class Answer {
  private(set) var isOpen: Bool?

  init(_ capture: MicrophoneCapture) {
    Task { isOpen = await capture.opened() }
  }
}

/// One conversation runs in a process (`VoiceAudioSession.active`), and it takes the microphone of
/// every dictation, so the tests that start one or the other run one by one.
@MainActor @Suite(.serialized, .systemAudio) struct TheMicrophone {
  @Test func aHeldEngineStartLeavesTheMainActorFreeAndIsGivenUp() async throws {
    let gate = AudioGate()
    let (held, next) = (FakeAudioEngine(starting: gate), FakeAudioEngine())
    let bench = Bench(engines: Supply(held, next))
    let opening = Opening(bench.session)
    try await bench.isHeld(at: gate)
    await mainActorRuns()
    #expect(!opening.returned && !bench.session.engineIsRunning)
    bench.deadline.pass()
    await #expect(throws: VoiceAudioError.noInput) { try await opening.outcome() }
    #expect(VoiceAudioSession.active == nil)
    // Asked again while the system still has the first: refused at once.
    await #expect(throws: VoiceAudioError.noInput) {
      try await Opening(bench.session).outcome()
    }
    #expect(bench.engines.taken == 1)

    gate.letGo()
    try await bench.idle()
    #expect(held.stops == 1)
    try await Opening(bench.session).outcome()
    #expect(bench.session.engineIsRunning && VoiceAudioSession.active === bench.session)
    bench.session.stop()
    #expect(!bench.session.engineIsRunning && VoiceAudioSession.active == nil)
    try await bench.idle()
    #expect(next.stops == 1)
  }

  @Test(arguments: [false, true]) func heldStartEndsOnStopOrChange(changed: Bool) async throws {
    let (gate, told) = (AudioGate(), Tally())
    let engine = FakeAudioEngine(starting: gate)
    let bench = Bench(engines: Supply(engine))
    bench.session.onFailure = { _ in told.add() }
    let opening = Opening(bench.session)
    try await waitUntil { gate.entered == 1 }
    if changed { engine.change() } else { bench.session.stop() }
    let end = await #expect(throws: (any Error).self) { try await opening.outcome() }
    #expect(end is CancellationError != changed)
    #expect(end as? VoiceAudioError == (changed ? .busy(VoiceAudioSession.deviceChanged) : nil))
    gate.letGo()
    try await bench.idle()
    #expect(engine.stops == 1 && !bench.session.engineIsRunning && told.count == 0)
  }

  @Test func theConversationSpeaksOnItsEngineAndEndsWhenTheSystemChangesIt() async throws {
    let (first, second) = (FakeAudioEngine(), FakeAudioEngine())
    let bench = Bench(engines: Supply(first, second))
    var told: [String] = []
    bench.session.onFailure = { told.append($0) }
    try await Opening(bench.session).outcome()
    let speaking = Speaking(on: bench.session)
    try await waitUntil { speaking.started == 1 }
    first.speaker.moveTo(0.25)
    #expect(bench.players.taken == 0 && bench.session.playbackPosition == 0.25)
    first.change()
    try await speaking.outcome()
    #expect(told == ["The audio device changed. Start the conversation again."])
    try await bench.idle()
    #expect(first.stops == 1 && first.speaker.stops == 1)
    // The engine that was let go of has nothing to say about the next one or speaker-only playback.
    try await Opening(bench.session).outcome()
    first.change()
    await mainActorRuns()
    #expect(bench.session.engineIsRunning && told.count == 1)
    try bench.session.startPlayback()
    let readAloud = Speaking(on: bench.session)
    try await waitUntil { readAloud.started == 1 }
    second.change()
    await mainActorRuns()
    #expect(!readAloud.returned && told.count == 1)
    bench.session.stop()
    try await readAloud.outcome()
    try await bench.idle()
  }

  @Test func aDictationJoinsAConversationThatIsOpeningAndIsHandedBackWhenItStops() async throws {
    let both = Both()
    let (gate, bench, capture) = (both.gate, both.bench, both.capture)
    let (conversation, own) = (both.conversation, both.own)
    let opening = Opening(bench.session)
    try await waitUntil { gate.entered == 1 }
    let heard = Tally()
    capture.start { _ in heard.add() }
    let answer = Answer(capture)
    await mainActorRuns()
    // It has joined, and nobody listens yet.
    #expect(bench.session.foreignCaptureActive && answer.isOpen == nil)
    gate.letGo()
    try await opening.outcome()
    try await waitUntil { answer.isOpen == true }
    try conversation.deliver()
    #expect(heard.count == 1 && own.starts == 0)

    bench.session.stop()
    #expect(await capture.opened())
    #expect(own.starts == 1)
    // The conversation's last buffers are not the dictation's any more.
    try conversation.deliver()
    try own.deliver()
    #expect(heard.count == 2)
    capture.stop()
    try await bench.idle()
    #expect(own.stops == 1 && conversation.stops == 1)
  }

  @Test func aDictationThatWasOpeningWhenTheConversationBeganWaitsForItsMicrophone() async throws {
    let (ownGate, gate) = (AudioGate(), AudioGate())
    let bench = Bench(engines: Supply(FakeAudioEngine(starting: gate)))
    let own = FakeAudioEngine(starting: ownGate)
    let capture = MicrophoneCapture(line: bench.line) { own }
    capture.start { _ in }
    let answer = Answer(capture)
    try await waitUntil { ownGate.entered == 1 }
    let opening = Opening(bench.session)
    try await waitUntil { bench.session.foreignCaptureActive }
    // The engine it had asked for is stopped, and the conversation's is the next one to start.
    ownGate.letGo()
    try await waitUntil { gate.entered == 1 }
    await mainActorRuns()
    #expect(own.stops == 1 && answer.isOpen == nil)
    gate.letGo()
    try await opening.outcome()
    try await waitUntil { answer.isOpen == true }
    capture.stop()
    bench.session.stop()
    try await bench.idle()
  }

  @Test func aConversationRefusedDuringAHoldLeavesTheDictationItsMicrophone() async throws {
    let gate = AudioGate()
    let bench = Bench(FakeSpeechPlayer(starting: gate))
    let own = FakeAudioEngine()
    let capture = MicrophoneCapture(line: bench.line) { own }
    let heard = Tally()
    capture.start { _ in heard.add() }
    #expect(await capture.opened())
    try bench.session.startPlayback()
    let speaking = Speaking(on: bench.session)
    try await waitUntil { gate.entered == 1 && bench.deadline.armed == 2 }
    bench.deadline.pass()
    await #expect(throws: VoiceAudioError.noOutput) { try await speaking.outcome() }

    await #expect(throws: VoiceAudioError.noInput) {
      try await Opening(bench.session).outcome()
    }
    #expect(VoiceAudioSession.active == nil && bench.engines.taken == 0)
    #expect(await capture.opened())
    try own.deliver()
    #expect(heard.count == 1)
    gate.letGo()
    try await bench.idle()
    #expect(own.stops == 0)
    capture.stop()
    try await bench.idle()
  }

  @Test func aDictationMovedToAConversationTheSystemHoldsEndsWithTheReason() async throws {
    let both = Both()
    let (gate, bench, capture, own) = (both.gate, both.bench, both.capture, both.own)
    let ended = CaptureEnded(capture)
    capture.start { _ in }
    #expect(await capture.opened())
    let opening = Opening(bench.session)
    try await waitUntil { gate.entered == 1 && bench.deadline.armed == 2 }
    #expect(own.stops == 1 && bench.session.foreignCaptureActive)
    bench.deadline.pass()
    await #expect(throws: VoiceAudioError.noInput) { try await opening.outcome() }
    try await ended.forWantOfAMicrophone()
    #expect(own.starts == 1)
    gate.letGo()
    try await bench.idle()
  }

  @Test func aHeldMicrophoneEndsTheDictationWithTheReason() async throws {
    let gate = AudioGate()
    let bench = Bench()
    let (held, next) = (FakeAudioEngine(starting: gate), FakeAudioEngine())
    let engines = Supply(held, next)
    let (capture, ended, heard) = bench.dictation(engines)
    try await bench.isHeld(at: gate)
    await mainActorRuns()
    #expect(ended.reasons.isEmpty)
    bench.deadline.pass()
    #expect(!(await capture.opened()))
    try await ended.forWantOfAMicrophone()
    gate.letGo()
    try await bench.idle()
    #expect(held.stops == 1)

    capture.start { _ in heard.add() }
    #expect(await capture.opened())
    try next.deliver()
    #expect(heard.count == 1)
    capture.stop()
    // The engine stops a moment later: what it still delivers is not the dictation's.
    try next.deliver()
    #expect(heard.count == 1)
    try await bench.idle()
    #expect(next.stops == 1 && ended.reasons.count == 1)
  }

  @Test func aDictationDroppedWhileJoinedLeavesTheLoopHearing() throws {
    let session = VoiceAudioSession()
    var capture: MicrophoneCapture? = MicrophoneCapture()
    capture?.join(session, sink: { _ in })
    #expect(session.foreignCaptureActive)
    capture = nil
    #expect(!session.foreignCaptureActive)
    #expect(MicrophoneCapture.ownEngineCaptures.isEmpty)
  }

  @Test func aMicrophoneChangeContinuesOnTheNewDeviceAndFailsWhenNoneCanOpen() async throws {
    let gate = AudioGate()
    let bench = Bench()
    let (first, second, broken) = (
      FakeAudioEngine(), FakeAudioEngine(), FakeAudioEngine(starting: gate)
    )
    let engines = Supply(first, second, broken)
    let (capture, ended, heard) = bench.dictation(engines)
    #expect(await capture.opened())
    try first.deliver()
    #expect(heard.count == 1)

    first.change()
    try await waitUntil { second.starts == 1 }
    #expect(first.stops == 1 && ended.reasons.isEmpty)
    try second.deliver()
    #expect(heard.count == 2)

    second.change()
    try await waitUntil { gate.entered == 1 && bench.deadline.armed == 3 }
    bench.deadline.pass()
    try await ended.forWantOfAMicrophone()
    #expect(second.stops == 1)
    gate.letGo()
    try await bench.idle()
    #expect(broken.stops == 1)
  }

  @Test func aMicrophoneGivesUpAfterThreeSilentOpeningsAndResetsCountWhenAudioArrives() async throws
  {
    let bench = Bench()
    let engines = (0..<6).map { _ in FakeAudioEngine() }
    let supply = Supply(engines[0], engines[1], engines[2], engines[3], engines[4], engines[5])
    let (capture, ended, _) = bench.dictation(supply)
    #expect(await capture.opened())
    // Two silent changes, then audio arrives on engine 2 and resets the count.
    engines[0].change()
    try await waitUntil { engines[1].starts == 1 }
    engines[1].change()
    try await waitUntil { engines[2].starts == 1 }
    try engines[2].deliver()
    engines[2].change()
    try await waitUntil { engines[3].starts == 1 }
    #expect(ended.reasons.isEmpty)

    // Three silent openings in a row (engines 3, 4, 5) give up with the error.
    engines[3].change()
    try await waitUntil { engines[4].starts == 1 }
    engines[4].change()
    try await waitUntil { engines[5].starts == 1 }
    engines[5].change()
    try await ended.forWantOfAMicrophone()
    #expect(supply.taken == 6)
    try await bench.idle()
  }
}
