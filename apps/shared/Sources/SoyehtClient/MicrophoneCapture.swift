import AVFoundation
import Foundation
import SoyehtVoice
import os

/// The microphone, as every dictation engine uses it: the permission request and one running
/// audio engine whose buffers go to the engine's sink.
///
/// The sink runs on the realtime audio thread. It is `@Sendable` so it never inherits the main
/// actor from the engine that built it, and it must not touch main-actor state.
///
/// One engine owns the device. While a voice loop runs, that engine is the loop's echo-cancelled
/// session, and a capture joins it instead of opening the device: one that starts then joins at
/// once, and one that is running on its own engine when the loop starts is moved onto the session.
/// When the loop stops, a capture that it holds is handed back to an engine of its own, or ended
/// with `onEnded` when that fails.
///
/// The engine lives on `SystemAudio`: the system can hold its start for as long as it likes, and
/// neither `start` nor `stop` waits for it. `opened` does, and a start that fails, or is not over in
/// time, ends the capture with `onEnded`.
@MainActor public final class MicrophoneCapture {
  public typealias Sink = @Sendable (AVAudioPCMBuffer) -> Void

  /// The frames of one tap buffer, for every capture of the app.
  nonisolated static let tapBufferFrames: AVAudioFrameCount = 1_024
  /// Consecutive openings that deliver no audio before giving up on device changes.
  private static let maxSilentOpens = 3

  private struct Weak {
    weak var capture: MicrophoneCapture?
  }

  /// The captures that hold the device on an engine of their own. They are kept weakly: a capture
  /// that is dropped without `stop()` lets go of the device with its engine.
  private static var live: [Weak] = []

  /// The captures running on an engine of their own now.
  static var ownEngineCaptures: [MicrophoneCapture] {
    live = live.filter { $0.capture != nil }
    return live.compactMap(\.capture).filter { $0.own != nil }
  }

  private let line: SystemAudioLine
  private let makeEngine: @SystemAudio @Sendable () -> any MicrophoneEngine
  /// The engine of its own, from the request to start it until it is let go of.
  private var own: SystemAudioUse<any MicrophoneEngine>?
  /// Counts the engines asked for, so a change on one that was let go of is ignored.
  private var opens = 0
  private var silentOpens = 0
  private var sink: Sink?
  private var keeper: FormatKeeper?
  /// Set while this capture listens through the voice loop's session instead of its own engine.
  private var joined: (session: VoiceAudioSession, token: Int)?
  /// The capture ended without `stop()`: no engine of its own could be opened for it, when it
  /// started or when the loop that held it stopped, or its audio cannot be given on.
  public var onEnded: (@MainActor (any Error) -> Void)?

  public convenience init() { self.init(line: .shared) { SystemMicrophoneEngine() } }

  /// A test passes a line and an engine of its own.
  init(
    line: SystemAudioLine, makeEngine: @escaping @SystemAudio @Sendable () -> any MicrophoneEngine
  ) {
    self.line = line
    self.makeEngine = makeEngine
  }

  /// A capture that is dropped without `stop()` lets go of the device and of the loop's session.
  isolated deinit {
    if let joined { joined.session.detach(joined.token) }
    closeOwnEngine()
  }

  /// Asks for microphone access; the system answers on a background queue.
  public static func requestAccess() async -> Bool {
    #if os(iOS)
      await SystemCallback.value {
        AVAudioApplication.requestRecordPermission(completionHandler: $0)
      }
    #else
      await SystemCallback.value {
        AVCaptureDevice.requestAccess(for: .audio, completionHandler: $0)
      }
    #endif
  }

  /// The permission outcome as a recognizer reports it.
  public static func authorization() async -> DictationAuthorization {
    await requestAccess() ? .authorized : .denied(.microphone)
  }

  /// Starts delivering buffers to `sink`. Replaces a capture that is already running. While a
  /// voice loop runs, the capture joins its echo-cancelled session rather than opening the device.
  /// It returns at once: `opened` waits for the microphone, and `onEnded` says why there is none.
  public func start(_ sink: @escaping Sink) {
    stop()
    let keeper = FormatKeeper { [weak self] error in
      Task { @MainActor in self?.fail(error) }
    }
    let sink: Sink = { buffer in
      if let steady = keeper.steady(buffer) { sink(steady) }
    }
    self.keeper = keeper
    self.sink = sink
    if let session = VoiceAudioSession.active {
      joined = (session, session.attach(sink, owner: self))
      return
    }
    openOwnEngine(sink)
  }

  /// Waits for the start to be over: true when the microphone is heard, on an engine of its own or
  /// through the loop's session. A capture that is moved from one to the other meanwhile waits for
  /// the one it was moved to.
  public func opened() async -> Bool {
    while true {
      if let session = joined?.session {
        await session.settled()
        if joined?.session === session { return true }
      } else if let opening = own {
        await opening.settled()
        if own === opening { return opening.device != nil }
      } else {
        return false
      }
    }
  }

  public func stop() {
    silentOpens = 0
    // The engine stops a moment later than this returns: what it still delivers is not passed on.
    keeper?.end()
    keeper = nil
    sink = nil
    if let joined {
      joined.session.detach(joined.token)
      self.joined = nil
      return
    }
    #if os(iOS)
      // The loop's session is its own: a dictation ending must not deactivate it. A start that was
      // refused took nothing.
      let givesBack = own?.wasAsked == true && VoiceAudioSession.active == nil
    #endif
    closeOwnEngine()
    #if os(iOS)
      if givesBack {
        line.run { releaseAudioSession("dictation_audio_session_release_failed", key: "dictation") }
      }
    #endif
  }

  /// The microphone was not opened, or its audio cannot be given to the sink any more (a change of
  /// format that cannot be converted): the capture ends and says why, rather than going on with a
  /// hole in what the recognizer hears.
  func fail(_ error: any Error) {
    guard sink != nil || joined != nil else { return }
    stop()
    onEnded?(error)
  }

  private func openOwnEngine(_ sink: @escaping Sink) {
    opens += 1
    let mine = opens
    let delivered = OSAllocatedUnfairLock(initialState: false)
    let monitored: Sink = { buffer in
      delivered.withLock { if !$0 { $0 = true } }
      sink(buffer)
    }
    let changed: @Sendable () -> Void = { [weak self] in
      Task { @MainActor in
        guard let self, self.opens == mine, let sink = self.sink else { return }
        if delivered.withLock({ $0 }) {
          self.silentOpens = 0
        } else {
          self.silentOpens += 1
          if self.silentOpens >= Self.maxSilentOpens {
            self.fail(VoiceAudioError.noInput)
            return
          }
        }
        self.closeOwnEngine()
        self.openOwnEngine(sink)
      }
    }
    let opening = SystemAudioUse<any MicrophoneEngine>(
      on: line, orThrow: VoiceAudioError.noInput, make: makeEngine,
      start: { engine, checkWanted in
        try engine.start(monitored, changed: changed, checkWanted: checkWanted)
      },
      stop: { $0.stop() })
    own = opening
    Self.live = Self.live.filter { $0.capture != nil }
    if !Self.live.contains(where: { $0.capture === self }) { Self.live.append(Weak(capture: self)) }
    Task { [weak self] in
      do {
        try await opening.opened()
      } catch {
        // One that was let go of (a stop, a move to the loop's session) has not failed.
        guard let self, self.own === opening else { return }
        self.fail(error)
      }
    }
  }

  private func closeOwnEngine() {
    opens += 1
    own?.close()
    own = nil
  }

  /// The voice loop starts: the capture lets go of the device and keeps its sink, which the loop's
  /// session takes (`join`) or gives back (`handBack`).
  func release() -> Sink? {
    closeOwnEngine()
    return sink
  }

  func join(_ session: VoiceAudioSession, sink: @escaping Sink) {
    joined = (session, session.attach(sink, owner: self))
  }

  /// The voice loop stops: an engine of the capture's own again, or an end with the reason.
  func handBack() {
    joined = nil
    silentOpens = 0
    if let sink { openOwnEngine(sink) }
  }

  /// Built outside the main actor: the tap block runs on the audio thread.
  nonisolated static func tap(_ sink: @escaping Sink) -> AVAudioNodeTapBlock {
    { buffer, _ in sink(buffer) }
  }
}

/// Keeps the buffers of a capture in the format of its first one. A capture that moves from an engine
/// of its own to the loop's session (or back) changes the format of its audio, and a recognizer that
/// is in the middle of a request must not see that.
final class FormatKeeper: @unchecked Sendable {
  typealias Conversion = @Sendable (AVAudioPCMBuffer, AVAudioFormat) throws -> AVAudioPCMBuffer

  private let lock = NSLock()
  private let failed: @Sendable (any Error) -> Void
  private let custom: Conversion?
  private var first: AVAudioFormat?
  private var converter: AudioResampler?
  private var broken = false

  /// `failed` is told once, when a buffer cannot be converted, and nothing more is passed on.
  init(
    convert: Conversion? = nil, failed: @escaping @Sendable (any Error) -> Void
  ) {
    self.failed = failed
    custom = convert
  }

  /// The capture was stopped: nothing more is passed on.
  func end() { lock.withLock { broken = true } }

  /// The buffer in the first format, or nil when it cannot be converted or the capture is over.
  func steady(_ buffer: AVAudioPCMBuffer) -> AVAudioPCMBuffer? {
    lock.withLock {
      guard !broken else { return nil }
      guard let first else {
        first = buffer.format
        return buffer
      }
      if buffer.format == first { return buffer }
      do {
        if let custom { return try custom(buffer, first) }
        let resampler = converter ?? AudioResampler(format: first)
        converter = resampler
        return try resampler.convert(buffer)
      } catch {
        broken = true
        failed(error)
        return nil
      }
    }
  }
}
