import Foundation
import Observation
import SoyehtProtocol
import os

/// What the person said, and the part of the avatar's last reply they heard if they talked over it.
public struct VoiceTurn: Equatable, Sendable {
  public let text: String
  /// The words of the reply that were played before the person interrupted, or nil when they did
  /// not interrupt a reply. The pane decides how the agent is told.
  public let heardOfInterruptedReply: String?

  public init(text: String, heardOfInterruptedReply: String? = nil) {
    self.text = text
    self.heardOfInterruptedReply = heardOfInterruptedReply
  }
}

public struct VoiceLoopOptions: Sendable {
  public var turn = VoiceTurnConfig()
  /// The language the person speaks, as the recognizer takes it, or nil for the recognizer's own.
  public var language: String?
  public var vocabulary: [String] = []
  public var voice = SpeechSynthesisOptions()
  public var sentences = SentenceChunker()
  /// The loop ends with a message when the microphone delivers no audio for this long, or when it
  /// delivers none at all within `firstBuffer` of the start.
  public var watchdog = Duration.milliseconds(ClientPolicy.voiceWatchdogMs)
  public var firstBuffer = Duration.milliseconds(ClientPolicy.voiceFirstBufferMs)

  public init() {}
}

public enum VoiceLoopError: LocalizedError, Equatable {
  case notAuthorized(String)

  public var errorDescription: String? {
    switch self {
    case .notAuthorized(let reason): reason
    }
  }
}

/// The voice loop of an avatar pane, in the client that has the microphone (ADR 0166 section 5):
/// the microphone, the voice-activity and end-of-turn models and the turn machine decide when the
/// person has spoken; a recognizer turns the audio into text that goes out as a `VoiceTurn`; the
/// agent's replies come back as text, are cut into sentences, spoken one by one, and can be talked over.
///
/// The controller holds no conversation rules of its own: when to listen, speak or give way is
/// `VoiceTurnMachine`, and what the agent says and how is the agent's. The pane drives it: `start`,
/// `replyUpdated` for each growth of a message of the avatar (with the message's identity, so late
/// words of a cancelled reply are never spoken), `replyEnded` when a turn's reply is over with
/// nothing to say, and the two callbacks. A reply is spoken whether or not a voice turn preceded it.
///
/// One engine owns the microphone (`VoiceAudioSession`): a dictation that runs while the loop does
/// shares its session, and the loop hears silence from the microphone meanwhile.
///
/// For the stage: `state`, `phase`, `inputLevel`, `outputLevel`, and `currentSpeech` with
/// `playbackPosition`, the audio and timings of the sentence being heard.
@MainActor @Observable public final class VoiceLoopController {
  public private(set) var state = VoiceTurnState.idle
  public private(set) var phase = VoiceTurnPhase.off
  /// What the recognizer has heard of the person's turn so far.
  public private(set) var partialTranscript = ""
  /// The microphone's loudness, 0 to 1, per frame.
  public private(set) var inputLevel: Float = 0
  /// The loudness of what is playing, 0 to 1, about every 16 ms while the avatar speaks.
  public private(set) var outputLevel: Float = 0
  /// The sentence being heard, with the audio and the timings the voice reported.
  public private(set) var currentSpeech: SynthesizedSpeech?
  public private(set) var currentSentence: String?
  /// The microphone is open: the person can be heard. False while the loop only speaks.
  public private(set) var listens = false
  /// Why the last thing failed (a recognizer, a voice, a model, the audio), until the next turn
  /// starts. A failure of the audio ends the loop.
  public private(set) var failure: String?

  /// The person finished a turn: send it to the avatar's agent.
  @ObservationIgnored public var onTurn: (@MainActor (VoiceTurn) -> Void)?
  /// The agent's reply is no longer wanted (the person spoke, or stopped it): cancel it.
  @ObservationIgnored public var onCancelReply: (@MainActor () -> Void)?

  @ObservationIgnored let audio: any VoiceAudio
  @ObservationIgnored private var makeRecognizer: @MainActor () -> any SpeechRecognizing
  @ObservationIgnored private var synthesizer: any SpeechSynthesizing
  @ObservationIgnored private let frontEnd: VoiceFrontEnd
  @ObservationIgnored private let endOfTurn: any EndOfTurnDetecting
  @ObservationIgnored package private(set) var options: VoiceLoopOptions
  @ObservationIgnored private let cleanup: Cleanup

  @ObservationIgnored private var machine: VoiceTurnMachine
  @ObservationIgnored private var startToken = 0
  @ObservationIgnored private var feeding: Task<Void, Never>?
  @ObservationIgnored private var watching: Task<Void, Never>?
  @ObservationIgnored private let audioStamp = AudioStamp()
  @ObservationIgnored private var clock = 0

  @ObservationIgnored private var recognizer: (any SpeechRecognizing)?
  @ObservationIgnored private var recognition = 0
  @ObservationIgnored private var lastPartial = ""
  @ObservationIgnored private var recognizerFailedInTurn = false
  @ObservationIgnored private var endOfTurnCheck: Task<Void, Never>?

  @ObservationIgnored private var replies: ReplyFeed
  @ObservationIgnored private var sentences: [String] = []
  /// A sentence whose voice is ready but that was not spoken because the person began to talk: it
  /// is spoken first when the floor is free, with the audio it already has.
  @ObservationIgnored private var held: (sentence: String, speech: SynthesizedSpeech)?
  /// The voice's work on the sentence after the one being spoken (or held), started ahead of time
  /// and kept until that sentence is taken, so it is made once.
  @ObservationIgnored private var prefetched:
    (sentence: String, speech: Task<SynthesizedSpeech, any Error>)?
  @ObservationIgnored private var played: [String] = []
  /// A turn was sent and its reply has not begun: the loop is still thinking, not done.
  @ObservationIgnored private var awaitingReply = false
  @ObservationIgnored private var speaking: Task<Void, Never>?
  /// Counts the times speaking was cut off, so a task that was cancelled does not undo its successor.
  @ObservationIgnored private var speechEpoch = 0
  /// The voice's work in flight, by number; each is released when it is done.
  @ObservationIgnored private var synthesizing: [Int: Task<SynthesizedSpeech, any Error>] = [:]
  @ObservationIgnored private var synthesisCount = 0
  @ObservationIgnored private var ticker: Task<Void, Never>?
  /// A sentence was given to the audio and the system has not started it: nothing is heard of it.
  @ObservationIgnored private var startingSentence = false
  /// The person had begun to talk when the system started the sentence, so it was cut at once.
  @ObservationIgnored private var gaveWay = false
  /// The failure of the audio that `failure` says, until a sentence is heard again.
  @ObservationIgnored private var playbackFailure: (any Error)?
  /// The last sentence had no speaker to play on, and none was heard since.
  package var lacksSpeaker: Bool {
    failure != nil && failure == playbackFailure?.localizedDescription
      && playbackFailure as? VoiceAudioError == .noOutput
  }
  /// Two synthesis failures in a row mean the voice is broken; drop the rest of the reply.
  private static let maxSynthesisFailures = 2
  @ObservationIgnored private var synthesisFailures = 0
  @ObservationIgnored private var heardOnInterruption: String?

  public init(
    audio: any VoiceAudio, recognizer: @escaping @MainActor () -> any SpeechRecognizing,
    synthesizer: any SpeechSynthesizing, activity: any VoiceActivityDetecting,
    endOfTurn: any EndOfTurnDetecting = SilenceEndOfTurn(),
    options: VoiceLoopOptions = VoiceLoopOptions()
  ) {
    self.audio = audio
    makeRecognizer = recognizer
    self.synthesizer = synthesizer
    frontEnd = VoiceFrontEnd(detector: activity)
    self.endOfTurn = endOfTurn
    self.options = options
    machine = VoiceTurnMachine(options.turn)
    replies = ReplyFeed(sentences: options.sentences)
    cleanup = Cleanup(audio)
    audio.onFailure = { [weak self] reason in self?.audioFailed(reason) }
  }

  /// When the microphone last delivered a buffer, stamped where it arrives (the audio thread): the
  /// loop's own work cannot be what makes it late. Until the first buffer, the count is from the
  /// start, against a longer limit (a Bluetooth microphone takes a while to open).
  package final class AudioStamp: Sendable {
    private struct Times {
      var started = SuspendingClock.now
      var last: SuspendingClock.Instant?
    }
    private let times = OSAllocatedUnfairLock(initialState: Times())

    package init() {}

    package func mark() { times.withLock { $0.last = .now } }
    /// Counts from `now` again, against the limit that was running.
    package func countAgain(from now: SuspendingClock.Instant) {
      times.withLock { if $0.last == nil { $0.started = now } else { $0.last = now } }
    }
    func reset() { times.withLock { $0 = Times() } }

    /// How long the audio has been missing, and whether it has ever come.
    package func silence(at now: SuspendingClock.Instant) -> (duration: Duration, arrived: Bool) {
      times.withLock { (now - ($0.last ?? $0.started), $0.last != nil) }
    }
  }

  /// Stops the audio of a controller that is dropped while it runs.
  private final class Cleanup: Sendable {
    nonisolated(unsafe) private let audio: any VoiceAudio

    init(_ audio: any VoiceAudio) { self.audio = audio }

    deinit {
      let audio = audio
      Task { @MainActor in audio.stop() }
    }
  }

  /// The audio clock of the microphone, in milliseconds.
  public var now: Int { clock }

  /// Seconds of the current sentence that have been heard.
  public var playbackPosition: Double { audio.playbackPosition }

  // MARK: Lifecycle

  /// Asks for the microphone and speech recognition, then listens. Throws when the person refuses
  /// or the microphone is not available. A `stop` or a newer `start` that comes while the person is
  /// answering the permission prompt, or while the system opens the microphone, cancels this one.
  public func start() async throws {
    guard phase == .off else { return }
    startToken += 1
    let token = startToken
    switch await makeRecognizer().authorize() {
    case .authorized: break
    case .denied(let permission):
      throw VoiceLoopError.notAuthorized(permission.refusal(.conversation))
    case .unavailable(let reason): throw VoiceLoopError.notAuthorized(reason)
    }
    guard token == startToken, phase == .off else { return }
    await frontEnd.reset()
    guard token == startToken, phase == .off else { return }
    let (samples, handoff) = AsyncStream.makeStream(of: [Float].self)
    let stamp = audioStamp
    stamp.reset()
    do {
      try await audio.start {
        stamp.mark()
        handoff.yield($0)
      }
    } catch {
      // Whoever cancelled this start has already let go of the audio.
      guard token == startToken else { return }
      throw error
    }
    guard token == startToken, phase == .off else { return }
    clock = 0
    failure = nil
    feeding?.cancel()
    feeding = Task { [weak self] in
      for await chunk in samples {
        guard let self else { return }
        await self.feed(chunk)
      }
    }
    watching?.cancel()
    watching = Task { [weak self, watchdog = options.watchdog, first = options.firstBuffer] in
      // Time the process did not run (a stop in a debugger, a suspension) is not the microphone's
      // silence: a wake that is later than the limit starts the count again.
      let beat = watchdog / 3
      var woke = SuspendingClock.now
      while !Task.isCancelled {
        do { try await Task.sleep(for: beat, clock: .suspending) } catch { return }
        guard let self else { return }
        let now = SuspendingClock.now
        let late = now - woke - beat > watchdog
        woke = now
        if late {
          self.audioStamp.countAgain(from: now)
        } else {
          self.checkAudioFlows(within: watchdog, firstBuffer: first)
        }
      }
    }
    listens = true
    send(.start)
  }

  /// Speaks what the agent says and listens to nothing: no microphone, no permission. The person
  /// types and the avatar answers aloud. Stop it and `start` it to talk.
  public func startSpeaking() throws {
    guard phase == .off else { return }
    startToken += 1
    try audio.startPlayback()
    clock = 0
    failure = nil
    listens = false
    send(.start)
  }

  public func stop() {
    startToken += 1
    listens = false
    send(.stop)
    feeding?.cancel()
    feeding = nil
    watching?.cancel()
    watching = nil
    endOfTurnCheck?.cancel()
    endOfTurnCheck = nil
    cancelRecognition()
    recognizerFailedInTurn = false
    dropReplies()
    partialTranscript = ""
    inputLevel = 0
    audio.stop()
  }

  private static let recognizerTimeout = "The speech recognizer did not answer in time."

  /// Clears a prior recognizer-timeout notice when the conversation moves on.
  package func clearRecognizerTimeout() {
    if failure == Self.recognizerTimeout { failure = nil }
  }

  /// The person pressed the key or clicked to stop the avatar, or to drop what they were saying.
  public func interrupt() {
    // The turn machine knows a sentence from the moment it is heard. One whose speaker start is
    // held cancels the reply; one still synthesizing, queued or held is silenced without
    // cancelling an agent turn.
    if phase == .waiting {
      if startingSentence {
        stopPlayback()
        cancelReply()
      } else if speaking != nil || !sentences.isEmpty || held != nil {
        stopPlayback()
        dropReplies()
      }
    } else if startingSentence, phase == .waitingReply || phase == .probingWait {
      stopPlayback()
    }
    send(.interrupt)
  }

  /// Updates the voice and hearing configuration while the loop runs. A sentence currently playing
  /// finishes without being cut; prefetched or held sentences re-synthesize with the new voice.
  public func reconfigure(
    recognizer: @escaping @MainActor () -> any SpeechRecognizing,
    language: String?, vocabulary: [String],
    synthesizer: any SpeechSynthesizing, voice: SpeechSynthesisOptions
  ) {
    makeRecognizer = recognizer
    options.language = language
    options.vocabulary = vocabulary
    self.synthesizer = synthesizer
    options.voice = voice
    if let prefetched {
      prefetched.speech.cancel()
      self.prefetched = nil
    }
    if let held {
      sentences.insert(held.sentence, at: 0)
      self.held = nil
    }
  }

  private func audioFailed(_ reason: String) {
    stop()
    failure = reason
  }

  private func checkAudioFlows(within limit: Duration, firstBuffer: Duration) {
    guard phase != .off else { return }
    let silence = audioStamp.silence(at: .now)
    if silence.arrived, silence.duration > limit {
      audioFailed("The microphone stopped delivering audio.")
    } else if !silence.arrived, silence.duration > firstBuffer {
      audioFailed("The microphone did not deliver any audio.")
    }
  }

  // MARK: Microphone

  /// Microphone samples, 16 kHz mono, in order: framed and read off the main actor, then given
  /// to the turn machine.
  func feed(_ samples: [Float]) async {
    let token = startToken
    let result = await frontEnd.process(samples)
    guard !Task.isCancelled, listens, phase != .off, token == startToken else { return }
    if let reason = result.failure { failure = reason }
    for frame in result.frames {
      clock = frame.at
      inputLevel = frame.level
      // A non-streaming recognizer answers once on its own deadline; do not trip finalizeTimeoutMs.
      if machine.awaitingFinal, recognizer?.streamsPartials == false { continue }
      // A dictation that shares the microphone is not the person talking to the avatar.
      send(.frame(probability: audio.foreignCaptureActive ? 0 : frame.probability))
    }
  }

  private func send(_ input: VoiceTurnInput) {
    let previous = machine.phase
    let hadWords = !lastPartial.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    let actions = machine.handle(input, at: clock)
    let submitted = actions.contains {
      if case .submit = $0 { return true }
      return false
    }
    let timedOut: Bool
    if case .frame = input, previous == .finalizing, actions.contains(.discardTurn),
      recognizer != nil, hadWords || submitted
    {
      timedOut = true
    } else {
      timedOut = false
    }
    for action in actions { perform(action) }
    if timedOut, failure == nil { failure = Self.recognizerTimeout }
    state = machine.state
    phase = machine.phase
    pump()
  }

  private func perform(_ action: VoiceTurnAction) {
    switch action {
    case .startTurn(let from): beginRecognition(from: from, probe: false)
    case .probeInterruption(let from): beginRecognition(from: from, probe: true)
    case .checkEndOfTurn(let id): checkEndOfTurn(id)
    case .finalizeTurn, .finishProbe: finishRecognizer()
    case .discardTurn, .dropProbe: cancelRecognition()
    case .submit(let text, let interrupted): submit(text, interrupted: interrupted)
    case .cancelReply: cancelReply()
    case .stopPlayback: stopPlayback()
    }
  }

  // MARK: The person's turn

  private func beginRecognition(from milliseconds: Int, probe: Bool) {
    cancelRecognition()
    lastPartial = ""
    if probe {
      recognizerFailedInTurn = false
    } else {
      partialTranscript = machine.carriedText
      if phase == .waiting {
        failure = nil
        recognizerFailedInTurn = false
      }
    }
    let id = recognition
    let recognizer = makeRecognizer()
    // Never from before a dictation left: the end of a dictated word is not the start of a turn.
    let from = max(milliseconds, audio.foreignLeftAt)
    let session = SpeechSessionOptions(language: options.language, vocabulary: options.vocabulary)
    do {
      try audio.listening(from: from) {
        try recognizer.start(session) { [weak self] event in self?.recognized(event, of: id) }
      }
      self.recognizer = recognizer
    } catch {
      failure = error.localizedDescription
    }
  }

  private func cancelRecognition() {
    recognizer?.cancel()
    recognizer = nil
    recognition += 1
  }

  /// The turn, or the probe, is over: the recognizer stops listening and gives its final text. When
  /// it has none to give, the text it had is the final one.
  private func finishRecognizer() {
    guard let recognizer else {
      send(.transcript(lastPartial, final: true))
      return
    }
    recognizer.finish()
  }

  private func recognized(_ event: SpeechEvent, of id: Int) {
    guard id == recognition else { return }
    switch event {
    case .partial(let text): hear(text, final: false)
    case .finishing: break
    case .final(let text): hear(text, final: true)
    case .failed(let reason):
      failure = reason
      if recognizerFailedInTurn, machine.phase == .hearing || machine.phase == .deciding {
        cancelRecognition()
        return
      }
      recognizerFailedInTurn = true
      hear(lastPartial, final: true, failed: true)
    }
  }

  /// What the recognizer heard. While it listens to someone talking over the avatar, that is mostly
  /// the avatar's own voice, so it is shown only once it has taken the turn.
  private func hear(_ text: String, final: Bool, failed: Bool = false) {
    lastPartial = text
    if final { cancelRecognition() }
    let probing = machine.phase == .probing || machine.phase == .probingWait
    if !probing { partialTranscript = machine.joinedTranscript(text) }
    send(.transcript(text, final: final))
    if probing, machine.phase == .hearing {
      partialTranscript = machine.carriedText.isEmpty ? text : machine.carriedText
      if !failed { failure = nil }
    }
  }

  private func checkEndOfTurn(_ id: Int) {
    endOfTurnCheck?.cancel()
    endOfTurnCheck = Task { [weak self, endOfTurn, frontEnd] in
      let window = await frontEnd.window()
      var complete = true
      var problem: String?
      do {
        complete = try await endOfTurn.isComplete(turn: window)
      } catch {
        problem = error.localizedDescription
      }
      guard !Task.isCancelled, let self else { return }
      if let problem { self.failure = problem }
      self.send(.endOfTurn(id: id, complete: complete))
    }
  }

  private func submit(_ text: String, interrupted: Bool) {
    clearRecognizerTimeout()
    let heard = interrupted ? heardOnInterruption : nil
    heardOnInterruption = nil
    played = []
    awaitingReply = true
    onTurn?(VoiceTurn(text: text, heardOfInterruptedReply: heard))
  }

  // MARK: The avatar's replies

  /// The message `id` of the avatar has grown to `markdown`, whole when `final`. Its sentences are
  /// spoken once the person is not talking; nothing is spoken for a message that was cancelled.
  public func replyUpdated(_ markdown: String, final: Bool, id: String) {
    guard phase != .off else { return }
    let update = replies.update(id: id, markdown: markdown, final: final)
    // The late words of a cancelled reply say nothing of the agent's current turn.
    guard update.accepted else { return }
    awaitingReply = false
    sentences += update.sentences
    pump()
  }

  /// The reply to the person's turn ended with nothing to say (it failed, or was only code).
  public func replyEnded(turnEnded: Bool = true, finishPending: Bool = true) {
    if turnEnded { awaitingReply = false }
    if finishPending { replies.finishPending() }
    pump()
  }

  /// The phases in which a sentence of the reply may start to play.
  private static let mayPlay: Set<VoiceTurnPhase> = [.waiting, .waitingReply, .playing, .probing]

  /// Speaks what waits when the person is not talking, and ends the reply when it is all said.
  private func pump() {
    guard speaking == nil, phase != .off else { return }
    let current = machine.phase
    if !sentences.isEmpty || held != nil {
      guard Self.mayPlay.contains(current) else { return }
      let epoch = speechEpoch
      speaking = Task { [weak self] in
        await self?.speakQueue()
        guard let self, self.speechEpoch == epoch else { return }
        self.speaking = nil
        self.pump()
      }
    } else if !awaitingReply, !replies.hasPending,
      [.waitingReply, .playing, .probing, .probingWait].contains(current)
    {
      played = []
      send(.replyFinished)
    }
  }

  /// Speaks the queue in order, the voice already working on the next sentence while one plays.
  private func speakQueue() async {
    while !Task.isCancelled, let (sentence, speech) = take() {
      if prefetched == nil, synthesisFailures == 0 {
        prefetched = sentences.first.map { ($0, synthesis(of: $0)) }
      }
      let heard: SynthesizedSpeech
      do {
        heard = try await speech.value
        try Task.checkCancellation()
      } catch is CancellationError {
        return
      } catch {
        // A voice that was cut off and fails late says nothing of the reply that speaks now.
        if Task.isCancelled { return }
        let reason = error.localizedDescription
        if failure != reason { failure = reason }
        synthesisFailures += 1
        if synthesisFailures >= Self.maxSynthesisFailures {
          dropReplies()
          pump()
          return
        }
        continue
      }
      synthesisFailures = 0
      // The avatar does not talk over the person: a sentence is held while they talk, and is
      // spoken when the machine says the floor is free.
      guard Self.mayPlay.contains(machine.phase) else {
        held = (sentence, heard)
        return
      }
      do {
        guard try await play(heard, saying: sentence) else {
          held = (sentence, heard)
          return
        }
        played.append(sentence)
      } catch is CancellationError {
        return
      } catch {
        // The same reason again (the speaker that is still held) is not news.
        let reason = error.localizedDescription
        if failure != reason { failure = reason }
      }
    }
  }

  /// The next sentence to speak with its audio on the way: the one that was held, the one whose
  /// voice is already working, or the first that waits.
  private func take() -> (String, Task<SynthesizedSpeech, any Error>)? {
    if let held {
      self.held = nil
      return (held.sentence, Task { held.speech })
    }
    if let started = prefetched, !sentences.isEmpty {
      prefetched = nil
      sentences.removeFirst()
      return started
    }
    guard let first = sentences.first else { return nil }
    sentences.removeFirst()
    return (first, synthesis(of: first))
  }

  private func synthesis(of sentence: String) -> Task<SynthesizedSpeech, any Error> {
    synthesisCount += 1
    let number = synthesisCount
    let task = Task { [synthesizer, voice = options.voice, weak self] in
      defer { Task { @MainActor in self?.synthesizing[number] = nil } }
      return try await synthesizer.synthesize(sentence, options: voice)
    }
    synthesizing[number] = task
    return task
  }

  /// Plays one sentence to its end; false when it gave way to the person. The avatar speaks (the
  /// state, the mouth, the sentence shown) from the moment the system has started it, so never for
  /// one that did not start.
  private func play(_ speech: SynthesizedSpeech, saying sentence: String) async throws -> Bool {
    let epoch = speechEpoch
    startingSentence = true
    gaveWay = false
    defer {
      startingSentence = false
      ticker?.cancel()
      ticker = nil
      outputLevel = 0
      currentSpeech = nil
      currentSentence = nil
    }
    do {
      try await audio.play(speech) { [weak self] in
        self?.started(speech, saying: sentence, epoch: epoch)
      }
    } catch {
      try Task.checkCancellation()
      playbackFailure = error
      throw error
    }
    try Task.checkCancellation()
    return !gaveWay
  }

  private func started(_ speech: SynthesizedSpeech, saying sentence: String, epoch: Int) {
    startingSentence = false
    // The person began to talk or stopped playback while the system was starting the speaker.
    guard speechEpoch == epoch, Self.mayPlay.contains(machine.phase) else {
      gaveWay = true
      audio.stopPlayback()
      return
    }
    // The speaker is back: what was said of it is no longer so.
    if let playbackFailure, failure == playbackFailure.localizedDescription { failure = nil }
    playbackFailure = nil
    clearRecognizerTimeout()
    currentSpeech = speech
    currentSentence = sentence
    send(.sentenceStarted(sentence))
    ticker = Task { [weak self] in
      while !Task.isCancelled {
        self?.updateOutputLevel()
        do { try await Task.sleep(for: .milliseconds(ClientPolicy.voiceOutputTickMs)) } catch {
          return
        }
      }
    }
  }

  private func updateOutputLevel() {
    guard let speech = currentSpeech else { return }
    outputLevel = SpeechEnvelope.level(
      of: speech.samples, sampleRate: speech.sampleRate, at: audio.playbackPosition)
  }

  private func stopPlayback() {
    heardOnInterruption = heardNow()
    cutSpeaking()
    audio.stopPlayback()
  }

  private func dropReplies() {
    cutSpeaking()
    replies.cancel()
    sentences = []
    held = nil
    played = []
    awaitingReply = false
  }

  private func cancelReply() {
    dropReplies()
    onCancelReply?()
  }

  private func cutSpeaking() {
    speechEpoch += 1
    speaking?.cancel()
    speaking = nil
    prefetched = nil
    synthesisFailures = 0
    for task in synthesizing.values { task.cancel() }
    synthesizing = [:]
  }

  /// What has been heard of the reply: the sentences played, and the part of the one playing that
  /// its position in the audio covers.
  private func heardNow() -> String {
    let seconds =
      currentSpeech.map { Double($0.samples.count) / Double(max($0.sampleRate, 1)) } ?? 0
    let position = audio.playbackPosition
    return HeardSpeech.text(
      played: played, current: currentSentence, fraction: seconds > 0 ? position / seconds : 0,
      timings: currentSpeech?.timings, position: position)
  }
}
