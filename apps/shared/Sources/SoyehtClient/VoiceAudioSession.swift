@preconcurrency import AVFoundation
import Foundation
import SoyehtProtocol

enum VoiceAudioError: LocalizedError, Equatable {
  case notRunning
  case unsupportedAudio
  case noInput
  case noOutput
  case busy(String)

  var errorDescription: String? {
    switch self {
    case .notRunning: "The microphone is not running."
    case .unsupportedAudio: "The speech could not be played."
    case .noInput: "There is no microphone to listen with."
    case .noOutput: "There is no speaker to play the voice on."
    case .busy(let reason): reason
    }
  }
}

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
/// The microphone tap and the player's completion run on audio threads: they are built outside the
/// main actor and never inherit it.
@MainActor public final class VoiceAudioSession: VoiceAudio {
  /// The session recognizers join, while one runs.
  public private(set) static weak var active: VoiceAudioSession?

  public var onFailure: (@MainActor (String) -> Void)?
  private let engine = AVAudioEngine()
  private let player = AVAudioPlayerNode()
  private let input = InputFanOut()
  private var running = false
  private var playerAttached = false
  private var tapInstalled = false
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
  private var playerRate = 0.0
  private var playback: Playback?
  /// The speaker alone is running (`startPlayback`): speech goes through `speaker`, not the engine.
  private var speakerOnly = false
  private var speaker: SpeakerPlayback?
  private var observers: [any NSObjectProtocol] = []

  /// The notifications that end the audio under the speaker alone (the audio session's, on iOS).
  private let speakerNotifications: [Notification.Name]
  /// Makes the player the speaker alone plays a speech on.
  private let makePlayer: SpeechPlayerFactory

  public convenience init() { self.init(speakerNotifications: Self.systemNotifications) }

  /// A test passes a notification of its own to end the speaker with, and a player of its own.
  init(
    speakerNotifications: [Notification.Name],
    makePlayer: @escaping SpeechPlayerFactory = { try AVAudioPlayer(data: $0) }
  ) {
    self.speakerNotifications = speakerNotifications
    self.makePlayer = makePlayer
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
  var engineIsRunning: Bool { engine.isRunning }

  public func start(onSamples: @escaping @Sendable ([Float]) -> Void) throws {
    stop()
    if let other = Self.active, other !== self {
      throw VoiceAudioError.busy("Another conversation is using the microphone.")
    }
    // A dictation that holds the device on its own engine lets go of it for the session.
    let moving = MicrophoneCapture.ownEngineCaptures.map { ($0, $0.release()) }
    do {
      try configure(onSamples)
    } catch {
      tearDown()
      for (capture, _) in moving { capture.handBack() }
      throw error
    }
    for (capture, sink) in moving {
      if let sink { capture.join(self, sink: sink) }
    }
  }

  /// The speaker alone: no microphone, no voice processing and no audio engine (the engine is the
  /// microphone's too, and a Mac asks the person for the microphone when it starts one), so nothing
  /// is asked of the person and a dictation does not join it (it is not the session recognizers
  /// join). Other audio is lowered while the avatar speaks.
  public func startPlayback() throws {
    stop()
    #if os(iOS)
      let session = AVAudioSession.sharedInstance()
      try session.setCategory(.playback, mode: .spokenAudio, options: [.duckOthers])
      try session.setActive(true)
    #endif
    speakerOnly = true
    running = true
    // A call, Siri or an alarm pauses the player without a word to its delegate: the session's
    // notifications are the only way to know (the engine's own change is not this player's).
    observe(speakerNotifications)
  }

  private func configure(_ onSamples: @escaping @Sendable ([Float]) -> Void) throws {
    #if os(iOS)
      // A conversation takes the audio the way a call does: other apps' audio stops while it runs,
      // and the loudspeaker is the default output.
      let session = AVAudioSession.sharedInstance()
      try session.setCategory(
        .playAndRecord, mode: .voiceChat, options: [.defaultToSpeaker, .allowBluetooth])
      try session.setActive(true)
    #endif
    let node = engine.inputNode
    try node.setVoiceProcessingEnabled(true)
    // On macOS the echo canceller also quiets the other audio of the Mac while it runs; the
    // lightest setting keeps it audible.
    node.voiceProcessingOtherAudioDuckingConfiguration = .init(
      enableAdvancedDucking: false, duckingLevel: .min)
    let format = node.outputFormat(forBus: 0)
    guard format.sampleRate > 0, format.channelCount > 0 else { throw VoiceAudioError.noInput }
    engine.attach(player)
    playerAttached = true
    _ = engine.mainMixerNode
    let resampler = try AudioResampler(sampleRate: Double(VoiceFrames.sampleRate))
    input.attach(Self.resampling(resampler, to: onSamples))
    node.installTap(
      onBus: 0, bufferSize: MicrophoneCapture.tapBufferFrames, format: format,
      block: Self.tap(input))
    tapInstalled = true
    engine.prepare()
    try engine.start()
    running = true
    Self.active = self
    observe([.AVAudioEngineConfigurationChange] + Self.systemNotifications)
  }

  public func stop() { tearDown() }

  private func tearDown() {
    for observer in observers { NotificationCenter.default.removeObserver(observer) }
    observers = []
    stopPlayback()
    speakerOnly = false
    if tapInstalled { engine.inputNode.removeTap(onBus: 0) }
    tapInstalled = false
    engine.stop()
    if playerAttached { engine.detach(player) }
    playerAttached = false
    input.reset()
    playerRate = 0
    loopStarting = false
    foreignLeftAt = 0
    let handedBack = foreign.values.compactMap(\.capture)
    foreign = [:]
    let wasRunning = running
    running = false
    if Self.active === self { Self.active = nil }
    #if os(iOS)
      if wasRunning {
        _ = ClientDiagnostics.attempt("voice_audio_session_release_failed", key: "voice") {
          try AVAudioSession.sharedInstance().setActive(
            false, options: .notifyOthersOnDeactivation)
        }
      }
    #endif
    for capture in handedBack { capture.handBack() }
  }

  /// The audio stopped under the loop: tell it why, once.
  private func fail(_ reason: String) {
    guard running else { return }
    tearDown()
    onFailure?(reason)
  }

  private func observe(_ names: [Notification.Name]) {
    observers = names.map { name in
      // The engine's own change is this engine's: another engine of the app changing is not.
      let source: AnyObject? = name == .AVAudioEngineConfigurationChange ? engine : nil
      return NotificationCenter.default.addObserver(forName: name, object: source, queue: nil) {
        [weak self] note in
        guard let reason = Self.failure(of: note) else { return }
        Task { @MainActor in self?.fail(reason) }
      }
    }
  }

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
    return "The audio device changed. Start the conversation again."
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

  public var playbackPosition: Double {
    if let speaker { return speaker.position }
    guard playback != nil, let time = player.lastRenderTime,
      let played = player.playerTime(forNodeTime: time), played.sampleRate > 0
    else { return 0 }
    return max(0, Double(played.sampleTime) / played.sampleRate)
  }

  public func play(_ speech: SynthesizedSpeech) async throws {
    if speakerOnly { return try await playOnSpeaker(speech) }
    guard running, engine.isRunning else { throw VoiceAudioError.notRunning }
    guard
      let format = AVAudioFormat(
        commonFormat: .pcmFormatFloat32, sampleRate: Double(speech.sampleRate), channels: 1,
        interleaved: false),
      let buffer = AVAudioPCMBuffer(
        pcmFormat: format, frameCapacity: AVAudioFrameCount(speech.samples.count)),
      let channel = buffer.floatChannelData?[0]
    else { throw VoiceAudioError.unsupportedAudio }
    speech.samples.withUnsafeBufferPointer {
      channel.update(from: $0.baseAddress!, count: $0.count)
    }
    buffer.frameLength = AVAudioFrameCount(speech.samples.count)
    stopPlayback()
    if playerRate != format.sampleRate {
      engine.disconnectNodeOutput(player)
      engine.connect(player, to: engine.mainMixerNode, format: format)
      playerRate = format.sampleRate
    }
    let playback = Playback()
    self.playback = playback
    await withTaskCancellationHandler {
      await withCheckedContinuation { continuation in
        playback.begin(continuation)
        player.scheduleBuffer(
          buffer, completionCallbackType: .dataPlayedBack, completionHandler: Self.done(playback))
        player.play()
      }
    } onCancel: {
      playback.finish()
      Task { @MainActor in self.player.stop() }
    }
    if self.playback === playback { self.playback = nil }
  }

  private func playOnSpeaker(_ speech: SynthesizedSpeech) async throws {
    stopPlayback()
    let playing = try SpeakerPlayback(speech, makePlayer: makePlayer)
    speaker = playing
    defer { if speaker === playing { speaker = nil } }
    try await withTaskCancellationHandler {
      try await playing.play()
    } onCancel: {
      Task { @MainActor in playing.finish() }
    }
  }

  public func stopPlayback() {
    playback?.finish()
    playback = nil
    speaker?.finish()
    speaker = nil
    if playerAttached { player.stop() }
  }

  /// Built outside the main actor: the tap block runs on the audio thread.
  nonisolated private static func tap(_ input: InputFanOut) -> AVAudioNodeTapBlock {
    { buffer, _ in input.deliver(buffer) }
  }

  nonisolated private static func done(_ playback: Playback)
    -> AVAudioPlayerNodeCompletionHandler
  {
    { _ in playback.finish() }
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

  /// Resumes the one caller waiting for a speech to end, once, from whichever side ends it first.
  private final class Playback: @unchecked Sendable {
    private let lock = NSLock()
    private var continuation: CheckedContinuation<Void, Never>?
    private var finished = false

    func begin(_ continuation: CheckedContinuation<Void, Never>) {
      let ended = lock.withLock {
        if !finished { self.continuation = continuation }
        return finished
      }
      if ended { continuation.resume() }
    }

    func finish() {
      let pending = lock.withLock {
        finished = true
        defer { continuation = nil }
        return continuation
      }
      pending?.resume()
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
      }
    }

    func deliver(_ buffer: AVAudioPCMBuffer) {
      guard
        let copy = AVAudioPCMBuffer(pcmFormat: buffer.format, frameCapacity: buffer.frameLength),
        let source = buffer.floatChannelData, let target = copy.floatChannelData
      else { return }
      copy.frameLength = buffer.frameLength
      for channel in 0..<Int(buffer.format.channelCount) {
        target[channel].update(from: source[channel], count: Int(buffer.frameLength))
      }
      lock.withLock {
        let entry = Heard(start: elapsed, buffer: copy)
        elapsed = entry.end
        heard.append(entry)
        heard.removeAll { $0.end < elapsed - Self.keptMs }
        for sink in sinks.values { sink(copy) }
      }
    }
  }
}
