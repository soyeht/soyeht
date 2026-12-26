@preconcurrency import AVFoundation
import Foundation
import SoyehtProtocol
import SoyehtVoice

/// The audio engine of a capture that has the microphone to itself. A test passes its own.
@SystemAudio protocol MicrophoneEngine: AnyObject, Sendable {
  /// Opens the microphone. `checkWanted` throws when the start was given up meanwhile: it is asked
  /// before each step the system can hold.
  func start(_ sink: @escaping MicrophoneCapture.Sink, checkWanted: () throws -> Void) throws
  /// Opens the microphone, notifying `changed` when the system changes the engine under it.
  func start(
    _ sink: @escaping MicrophoneCapture.Sink, changed: @escaping @Sendable () -> Void,
    checkWanted: () throws -> Void) throws
  func stop()
}

@SystemAudio extension MicrophoneEngine {
  func start(
    _ sink: @escaping MicrophoneCapture.Sink, changed: @escaping @Sendable () -> Void,
    checkWanted: () throws -> Void
  ) throws {
    try start(sink, checkWanted: checkWanted)
  }
}

/// The audio engine of a conversation: the microphone with the system's voice processing, and the
/// speaker that processing takes out of it. A test passes its own.
@SystemAudio protocol ConversationEngine: AnyObject, Sendable {
  /// Opens both. `changed` is told, from any thread, when the system changed the engine under it.
  func start(
    _ sink: @escaping MicrophoneCapture.Sink, changed: @escaping @Sendable () -> Void,
    checkWanted: () throws -> Void) throws
  func stop()
  func player(for speech: SynthesizedSpeech) throws -> any SpeechPlayer
}

/// Makes the player of one speech.
typealias SpeechPlayerFactory =
  @SystemAudio @Sendable (SynthesizedSpeech) throws ->
  any SpeechPlayer

/// Starts an engine that hands its microphone to `sink`. One that did not start has no tap.
@SystemAudio private func listen(
  with engine: AVAudioEngine, _ sink: @escaping MicrophoneCapture.Sink,
  checkWanted: () throws -> Void
) throws {
  let input = engine.inputNode
  let format = input.outputFormat(forBus: 0)
  // A tap in a format of no rate is an exception of the framework, not an error.
  guard format.sampleRate > 0, format.channelCount > 0 else { throw VoiceAudioError.noInput }
  input.installTap(
    onBus: 0, bufferSize: MicrophoneCapture.tapBufferFrames, format: format,
    block: MicrophoneCapture.tap(sink))
  do {
    engine.prepare()
    try checkWanted()
    try engine.start()
  } catch {
    input.removeTap(onBus: 0)
    throw error
  }
}

@SystemAudio final class SystemMicrophoneEngine: MicrophoneEngine {
  private let engine = AVAudioEngine()
  private var tapped = false
  private var observer: (any NSObjectProtocol)?

  func start(_ sink: @escaping MicrophoneCapture.Sink, checkWanted: () throws -> Void) throws {
    try start(sink, changed: {}, checkWanted: checkWanted)
  }

  func start(
    _ sink: @escaping MicrophoneCapture.Sink, changed: @escaping @Sendable () -> Void,
    checkWanted: () throws -> Void
  ) throws {
    #if os(iOS)
      let session = AVAudioSession.sharedInstance()
      try session.setCategory(.record, mode: .measurement, options: .duckOthers)
      try session.setActive(true, options: .notifyOthersOnDeactivation)
      try checkWanted()
    #endif
    try listen(with: engine, sink, checkWanted: checkWanted)
    tapped = true
    observer = NotificationCenter.default.addObserver(
      forName: .AVAudioEngineConfigurationChange, object: engine, queue: nil
    ) { notification in
      if (notification.object as? AVAudioEngine)?.isRunning == true { return }
      changed()
    }
  }

  func stop() {
    if let observer { NotificationCenter.default.removeObserver(observer) }
    observer = nil
    engine.stop()
    if tapped { engine.inputNode.removeTap(onBus: 0) }
    tapped = false
  }
}

@SystemAudio final class VoiceProcessingEngine: ConversationEngine {
  private let engine = AVAudioEngine()
  /// Shared with the main actor, as the player of `SoundFilePlayer` is. AVFoundation declares it
  /// `Sendable`, so the compiler does not guard it, and it answers under the lock of its engine,
  /// which a start or a stop holds while it waits for the system. So it is attached, connected,
  /// started and stopped on `SystemAudio` only, and the main actor reads its clock (`position`)
  /// only between a start and a stop (`SpeakerPlayback`).
  nonisolated private let node = AVAudioPlayerNode()
  private var attached = false
  private var tapped = false
  #if os(iOS)
    private var sessionTaken = false
  #endif
  private var rate = 0.0
  private var observer: (any NSObjectProtocol)?

  func start(
    _ sink: @escaping MicrophoneCapture.Sink, changed: @escaping @Sendable () -> Void,
    checkWanted: () throws -> Void
  ) throws {
    #if os(iOS)
      // A conversation takes the audio the way a call does: other apps' audio stops while it runs,
      // and the loudspeaker is the default output.
      let session = AVAudioSession.sharedInstance()
      try session.setCategory(
        .playAndRecord, mode: .voiceChat, options: [.defaultToSpeaker, .allowBluetooth])
      sessionTaken = true
      try session.setActive(true)
      try checkWanted()
    #endif
    let input = engine.inputNode
    try input.setVoiceProcessingEnabled(true)
    // On macOS the echo canceller also quiets the other audio of the Mac while it runs; the
    // lightest setting keeps it audible.
    input.voiceProcessingOtherAudioDuckingConfiguration = .init(
      enableAdvancedDucking: false, duckingLevel: .min)
    engine.attach(node)
    attached = true
    _ = engine.mainMixerNode
    try listen(with: engine, sink, checkWanted: checkWanted)
    tapped = true
    // The change of this engine: another engine of the app changing is not this one's.
    observer = NotificationCenter.default.addObserver(
      forName: .AVAudioEngineConfigurationChange, object: engine, queue: nil
    ) { _ in changed() }
  }

  func stop() {
    if let observer { NotificationCenter.default.removeObserver(observer) }
    observer = nil
    silence()
    if tapped { engine.inputNode.removeTap(onBus: 0) }
    tapped = false
    engine.stop()
    if attached { engine.detach(node) }
    attached = false
    rate = 0
    #if os(iOS)
      if sessionTaken { releaseAudioSession("voice_audio_session_release_failed", key: "voice") }
      sessionTaken = false
    #endif
  }

  func player(for speech: SynthesizedSpeech) throws -> any SpeechPlayer {
    guard
      let format = AVAudioFormat(
        commonFormat: .pcmFormatFloat32, sampleRate: Double(speech.sampleRate), channels: 1,
        interleaved: false),
      let buffer = AVAudioPCMBuffer(
        pcmFormat: format, frameCapacity: AVAudioFrameCount(speech.samples.count)),
      let channel = buffer.floatChannelData?[0]
    else { throw VoiceAudioError.unsupportedAudio }
    speech.samples.withUnsafeBufferPointer {
      if let samples = $0.baseAddress { channel.update(from: samples, count: $0.count) }
    }
    buffer.frameLength = AVAudioFrameCount(speech.samples.count)
    return EngineSpeechPlayer(engine: self, buffer: buffer)
  }

  /// Starting the node of an engine that does not run is an exception of the framework, not an
  /// error: the system can have stopped the engine by itself.
  fileprivate func play(_ buffer: AVAudioPCMBuffer, ended: @escaping @Sendable (Bool) -> Void)
    -> Bool
  {
    guard attached, engine.isRunning else { return false }
    if rate != buffer.format.sampleRate {
      engine.disconnectNodeOutput(node)
      engine.connect(node, to: engine.mainMixerNode, format: buffer.format)
      rate = buffer.format.sampleRate
    }
    node.scheduleBuffer(
      buffer, completionCallbackType: .dataPlayedBack, completionHandler: Self.heard(ended))
    node.play()
    return true
  }

  fileprivate func silence() {
    if attached { node.stop() }
  }

  /// Read by the main actor while a speech plays (`SpeechPlayer.currentTime`).
  fileprivate nonisolated var position: TimeInterval {
    guard let time = node.lastRenderTime, let played = node.playerTime(forNodeTime: time),
      played.sampleRate > 0
    else { return 0 }
    return max(0, Double(played.sampleTime) / played.sampleRate)
  }

  /// Built outside any actor: the engine calls it on a thread of its own.
  nonisolated private static func heard(_ ended: @escaping @Sendable (Bool) -> Void)
    -> @Sendable (AVAudioPlayerNodeCompletionCallbackType) -> Void
  {
    { _ in ended(true) }
  }
}

/// One speech on the engine of a conversation.
@SystemAudio private final class EngineSpeechPlayer: SpeechPlayer {
  nonisolated private let engine: VoiceProcessingEngine
  private let buffer: AVAudioPCMBuffer
  nonisolated let duration: TimeInterval

  init(engine: VoiceProcessingEngine, buffer: AVAudioPCMBuffer) {
    self.engine = engine
    self.buffer = buffer
    duration = Double(buffer.frameLength) / buffer.format.sampleRate
  }

  nonisolated var currentTime: TimeInterval { engine.position }
  func prepareToPlay() -> Bool { true }
  func play(ended: @escaping @Sendable (Bool) -> Void) -> Bool {
    engine.play(buffer, ended: ended)
  }
  func stop() { engine.silence() }
}

/// The player of the speaker alone: it opens no input and no audio engine.
@SystemAudio func systemSpeaker(_ speech: SynthesizedSpeech) throws -> any SpeechPlayer {
  try SoundFilePlayer(wav: WaveAudio.encode(speech.samples, sampleRate: speech.sampleRate))
}

#if os(iOS)
  /// Takes the phone's audio for the speaker alone: other apps' audio is lowered meanwhile.
  @SystemAudio func takeSpeakerSession() throws {
    do {
      let session = AVAudioSession.sharedInstance()
      try session.setCategory(.playback, mode: .spokenAudio, options: [.duckOthers])
      try session.setActive(true)
    } catch {
      ClientDiagnostics.reportOnce("voice_audio_session_failed", key: "voice", error: error)
      throw VoiceAudioError.noOutput
    }
  }

  /// Gives the audio back to the phone's other apps.
  @SystemAudio func releaseAudioSession(_ event: String, key: String) {
    _ = ClientDiagnostics.attempt(event, key: key) {
      try AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
    }
  }
#endif
