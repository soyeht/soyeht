@preconcurrency import AVFoundation
import Foundation
import SoyehtProtocol
import SoyehtVoice

/// One audio engine that listens and speaks together, so the system's voice processing can take the
/// speaker out of what the microphone hears: that is what lets a person talk over the avatar
/// through the loudspeaker.
///
/// One engine owns the microphone. A dictation that starts while this session runs joins it, one
/// that was running on an engine of its own is moved onto it, and both are handed back to an engine
/// of their own (or ended with an event) when it stops. Only the recognizers the voice loop starts
/// (inside `listening(from:_:)`) are the loop's; the others are `foreign`, and the loop hears silence
/// from the microphone while one is joined. Only one loop runs in a process. A loop's recognizers are
/// cancelled by the loop before it stops this session.
///
/// The state is the main actor's; the audio is not. The engine and the players live on `SystemAudio`,
/// where the system can hold their starts and stops for as long as it likes: a start is waited for
/// with a deadline, and `stop` and `stopPlayback` return at once. The microphone tap and the players'
/// completions run on audio threads: they are built outside every actor.
@MainActor public final class VoiceAudioSession: VoiceAudio {
  /// The session recognizers join, while one runs.
  public private(set) static weak var active: VoiceAudioSession?

  public var onFailure: (@MainActor (String) -> Void)?
  private let line: SystemAudioLine
  private let makeEngine: @SystemAudio @Sendable () -> any ConversationEngine
  /// The engine of the conversation, from the request to start it until `stop`.
  private var conversation: Conversation?
  private let input = InputFanOut()
  private var running = false
  /// The captures that wait for the start that is under way (`settled`).
  private var waiters: [CheckedContinuation<Void, Never>] = []
  /// Counts the engines asked for, so the change of one that was let go of is not the next one's.
  private var opens = 0
  /// Why the start that is under way can not go on.
  private var startFailure: VoiceAudioError?
  private var loopStarting = false
  /// The captures joined that the loop did not start, by their token, held weakly: one that is
  /// dropped is gone, and does not keep the loop deaf.
  private var foreign: [Int: WeakCapture] = [:]
  private struct WeakCapture {
    weak var capture: MicrophoneCapture?
  }
  /// When the last of them left, on the audio clock: a recognizer of the loop never starts from
  /// before it, so the end of a dictated word is not heard as the start of a turn.
  public private(set) var foreignLeftAt = 0
  /// The speaker alone is running (`startPlayback`): a speech opens it, and no engine.
  private var speakerOnly = false
  #if os(iOS)
    /// A speech of the speaker alone took the phone's audio, which is given back at the end.
    private var speakerTaken = false
  #endif
  /// The speech that plays, or that the system is starting.
  private var speaker: SpeakerPlayback?
  private var observers: [any NSObjectProtocol] = []

  /// The notifications that end the audio under the speaker alone (the audio session's, on iOS).
  private let speakerNotifications: [Notification.Name]
  /// Makes the player the speaker alone plays a speech on.
  private let makePlayer: SpeechPlayerFactory

  public convenience init() { self.init(speakerNotifications: Self.systemNotifications) }

  /// A test passes a notification of its own to end the speaker with, and a player, an engine and
  /// a line of its own.
  init(
    speakerNotifications: [Notification.Name], line: SystemAudioLine = .shared,
    makePlayer: @escaping SpeechPlayerFactory = { try systemSpeaker($0) },
    makeEngine: @escaping @SystemAudio @Sendable () -> any ConversationEngine = {
      VoiceProcessingEngine()
    }
  ) {
    self.speakerNotifications = speakerNotifications
    self.line = line
    self.makePlayer = makePlayer
    self.makeEngine = makeEngine
  }

  private static var systemNotifications: [Notification.Name] {
    #if os(iOS)
      [
        AVAudioSession.interruptionNotification, AVAudioSession.routeChangeNotification,
        AVAudioSession.mediaServicesWereResetNotification,
      ]
    #else
      []
    #endif
  }

  /// The audio engine, which owns the microphone, is running. The speaker alone never starts it.
  var engineIsRunning: Bool { conversation?.device != nil }

  public func start(onSamples: @escaping @Sendable ([Float]) -> Void) async throws {
    stop()
    if let other = Self.active, other !== self {
      throw VoiceAudioError.busy("Another conversation is using the microphone.")
    }
    // The system would refuse this start, and the dictation that it takes the microphone from.
    guard !line.isHeld else { throw VoiceAudioError.noInput }
    let resampler = try AudioResampler(sampleRate: Double(VoiceFrames.sampleRate))
    startFailure = nil
    // From here the microphone is this session's, though the system has yet to open it: a dictation
    // that starts now joins, and one that holds the device on an engine of its own is moved. Both
    // are handed back when the start fails.
    Self.active = self
    for capture in MicrophoneCapture.ownEngineCaptures {
      if let sink = capture.release() { capture.join(self, sink: sink) }
    }
    _ = input.attach(Self.resampling(resampler, to: onSamples))
    let opening = open(input.microphone())
    conversation = opening
    do {
      try await opening.opened()
    } catch {
      // `stop`, or another start, may have let go of everything already.
      if conversation === opening { tearDown() }
      throw startFailure ?? error
    }
    guard conversation === opening else { throw startFailure ?? CancellationError() }
    running = true
    observe(Self.systemNotifications)
    settle()
  }

  /// Returns when no start is under way: the microphone is open, or this session has let go of
  /// everything and handed its captures back.
  func settled() async {
    if conversation != nil, !running { await withCheckedContinuation { waiters.append($0) } }
  }

  private func settle() {
    let resumed = waiters
    waiters = []
    for waiter in resumed { waiter.resume() }
  }

  private typealias Conversation = SystemAudioUse<any ConversationEngine>

  private func open(_ sink: @escaping MicrophoneCapture.Sink) -> Conversation {
    opens += 1
    let mine = opens
    let changed: @Sendable () -> Void = { [weak self] in
      Task { @MainActor in
        guard let self, self.opens == mine else { return }
        self.fail(Self.deviceChanged)
      }
    }
    return Conversation(
      on: line, orThrow: VoiceAudioError.noInput, make: makeEngine,
      start: { engine, checkWanted in
        try engine.start(sink, changed: changed, checkWanted: checkWanted)
      }, stop: { $0.stop() })
  }

  /// The speaker alone: no microphone, no voice processing and no audio engine (the engine is the
  /// microphone's too, and a Mac asks the person for the microphone when it starts one), and a
  /// dictation does not join it (it is not the session recognizers join). Nothing is asked of the
  /// system here: each speech opens the speaker, so one that the system held does not end the
  /// reading aloud. Other audio is lowered while the avatar speaks.
  public func startPlayback() throws {
    stop()
    speakerOnly = true
    running = true
    // A call, Siri or an alarm pauses the player without a word to its delegate: the session's
    // notifications are the only way to know (the engine's own change is not this player's).
    observe(speakerNotifications)
  }

  public func stop() { tearDown() }

  private func tearDown() {
    for observer in observers { NotificationCenter.default.removeObserver(observer) }
    observers = []
    stopPlayback()
    opens += 1
    conversation?.close()
    conversation = nil
    #if os(iOS)
      if speakerTaken {
        line.run { releaseAudioSession("voice_audio_session_release_failed", key: "voice") }
      }
      speakerTaken = false
    #endif
    speakerOnly = false
    running = false
    input.reset()
    loopStarting = false
    foreignLeftAt = 0
    let handedBack = foreign.values.compactMap(\.capture)
    foreign = [:]
    if Self.active === self { Self.active = nil }
    for capture in handedBack { capture.handBack() }
    settle()
  }

  /// The audio stopped under the loop: tell it why, once. A start that is still under way throws
  /// the reason instead.
  private func fail(_ reason: String) {
    guard running || conversation != nil else { return }
    let started = running
    if !started { startFailure = VoiceAudioError.busy(reason) }
    tearDown()
    if started { onFailure?(reason) }
  }

  private func observe(_ names: [Notification.Name]) {
    let mine = opens
    observers = names.map { name in
      NotificationCenter.default.addObserver(forName: name, object: nil, queue: nil) {
        [weak self] note in
        guard let reason = Self.failure(of: note) else { return }
        Task { @MainActor in
          guard let self, self.opens == mine else { return }
          self.fail(reason)
        }
      }
    }
  }

  nonisolated static let deviceChanged =
    "The audio device changed. Start the conversation again."

  /// What a system audio notification means for the loop: nil when it changes nothing. These have to
  /// be checked on real devices: the reasons the system gives are not reproduced by a test.
  nonisolated private static func failure(of note: Notification) -> String? {
    #if os(iOS)
      switch note.name {
      case AVAudioSession.interruptionNotification:
        let kind = note.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt
        guard kind == AVAudioSession.InterruptionType.began.rawValue else { return nil }
        return "The conversation was interrupted by another app or a call."
      case AVAudioSession.routeChangeNotification:
        // A device that is added, or a category that is set, changes the route without ending it.
        let reason = note.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt
        guard reason == AVAudioSession.RouteChangeReason.oldDeviceUnavailable.rawValue else {
          return nil
        }
        return "The audio device was removed. Start the conversation again."
      case AVAudioSession.mediaServicesWereResetNotification:
        return "The system reset its audio. Start the conversation again."
      default: break
      }
    #endif
    return deviceChanged
  }

  public func listening(from milliseconds: Int, _ start: () throws -> Void) rethrows {
    input.replayFrom = milliseconds
    loopStarting = true
    defer {
      loopStarting = false
      input.replayFrom = nil
    }
    try start()
  }

  public var foreignCaptureActive: Bool { foreign.values.contains { $0.capture != nil } }

  /// A capture's microphone: the audio from the replay point on (for one the loop starts), then
  /// everything live.
  func attach(_ sink: @escaping MicrophoneCapture.Sink, owner: MicrophoneCapture) -> Int {
    let token = input.attach(sink)
    if !loopStarting { foreign[token] = WeakCapture(capture: owner) }
    return token
  }

  func detach(_ token: Int) {
    let wasForeign = foreign[token] != nil
    foreign[token] = nil
    input.detach(token)
    if wasForeign, !foreignCaptureActive { foreignLeftAt = input.elapsedMs }
  }

  public var playbackPosition: Double { speaker?.position ?? 0 }

  public func play(_ speech: SynthesizedSpeech, started: @escaping @MainActor () -> Void)
    async throws
  {
    let make: SystemAudioUse<any SpeechPlayer>.Make
    if speakerOnly {
      make = speakerPlayer(for: speech)
    } else if let engine = conversation?.device {
      // Held weakly: the last reference to an engine is let go of on `SystemAudio`.
      make = { [weak engine] in
        guard let engine else { throw VoiceAudioError.notRunning }
        return try engine.player(for: speech)
      }
    } else {
      throw VoiceAudioError.notRunning
    }
    guard speech.sampleRate > 0, !speech.samples.isEmpty else {
      throw VoiceAudioError.unsupportedAudio
    }
    stopPlayback()
    let playing = SpeakerPlayback(on: line, make: make)
    speaker = playing
    defer { if speaker === playing { speaker = nil } }
    try await withTaskCancellationHandler {
      _ = try await playing.play(started: started)
    } onCancel: {
      Task { @MainActor in playing.finish() }
    }
  }

  /// An iPhone's audio is taken with each speech, not when the reading aloud is switched on: when the
  /// system held it for one speech, the next one asks again. A dictation that records keeps it.
  private func speakerPlayer(for speech: SynthesizedSpeech) -> SystemAudioUse<any SpeechPlayer>.Make
  {
    let makePlayer = makePlayer
    #if os(iOS)
      if MicrophoneCapture.ownEngineCaptures.isEmpty {
        // A start that is refused at once takes nothing.
        speakerTaken = speakerTaken || !line.isHeld
        return {
          try takeSpeakerSession()
          return try makePlayer(speech)
        }
      }
    #endif
    return { try makePlayer(speech) }
  }

  public func stopPlayback() {
    speaker?.finish()
    speaker = nil
  }

  /// The loop's own sink: the buffers as 16 kHz samples. A buffer that cannot be converted is
  /// reported once and skipped.
  nonisolated private static func resampling(
    _ resampler: AudioResampler, to onSamples: @escaping @Sendable ([Float]) -> Void
  ) -> MicrophoneCapture.Sink {
    { buffer in
      do {
        onSamples(try resampler.samples(from: buffer))
      } catch {
        ClientDiagnostics.reportOnce(
          "voice_audio_resample_failed", key: "voice", error: error)
      }
    }
  }

  /// Hands each microphone buffer to every sink, and keeps the last two seconds so a sink that
  /// joins late can start from the past. The buffers are copied: the engine reuses its own.
  private final class InputFanOut: @unchecked Sendable {
    private struct Heard {
      let start: Double
      let buffer: AVAudioPCMBuffer
      var end: Double { start + Double(buffer.frameLength) * 1_000 / buffer.format.sampleRate }
    }

    private static let keptMs = Double(ClientPolicy.voiceHistoryMs)
    private let lock = NSLock()
    private var sinks: [Int: MicrophoneCapture.Sink] = [:]
    private var next = 0
    private var heard: [Heard] = []
    private var elapsed = 0.0
    private var replayFromMs: Int?
    /// Counts the resets, so the last buffers of a microphone that was let go of are not heard.
    private var epoch = 0

    var replayFrom: Int? {
      get { lock.withLock { replayFromMs } }
      set { lock.withLock { replayFromMs = newValue } }
    }

    func attach(_ sink: @escaping MicrophoneCapture.Sink) -> Int {
      lock.withLock {
        defer { next += 1 }
        if let from = replayFromMs {
          for past in heard where past.end > Double(from) { sink(past.buffer) }
          replayFromMs = nil
        }
        sinks[next] = sink
        return next
      }
    }

    /// How much audio the microphone has delivered, in milliseconds.
    var elapsedMs: Int { lock.withLock { Int(elapsed) } }

    func detach(_ token: Int) { lock.withLock { _ = sinks.removeValue(forKey: token) } }

    func reset() {
      lock.withLock {
        sinks = [:]
        heard = []
        elapsed = 0
        replayFromMs = nil
        epoch += 1
      }
    }

    /// What an engine started now delivers its microphone to. It is heard until `reset`: the engine
    /// stops a moment later than the session does.
    func microphone() -> MicrophoneCapture.Sink {
      let mine = lock.withLock { epoch }
      return { [self] buffer in deliver(buffer, of: mine) }
    }

    private func deliver(_ buffer: AVAudioPCMBuffer, of mine: Int) {
      guard
        let copy = AVAudioPCMBuffer(pcmFormat: buffer.format, frameCapacity: buffer.frameLength),
        let source = buffer.floatChannelData, let target = copy.floatChannelData
      else { return }
      copy.frameLength = buffer.frameLength
      for channel in 0..<Int(buffer.format.channelCount) {
        target[channel].update(from: source[channel], count: Int(buffer.frameLength))
      }
      lock.withLock {
        guard mine == epoch else { return }
        let entry = Heard(start: elapsed, buffer: copy)
        elapsed = entry.end
        heard.append(entry)
        heard.removeAll { $0.end < elapsed - Self.keptMs }
        for sink in sinks.values { sink(copy) }
      }
    }
  }
}
