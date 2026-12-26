import AVFoundation
import Foundation

/// One speech played on a `SpeechPlayer`. Nothing here waits for the system on the main actor: the
/// player lives on `SystemAudio`, its start has a deadline, and `finish` returns at once whatever
/// the system is doing.
///
/// The speaker alone uses the system's player (`SoundFilePlayer`) and not the audio engine of
/// `VoiceAudioSession`. The engine is the loop's microphone as much as its speaker, and a Mac asks
/// for the microphone when it starts one; this player opens no input, no voice processing and no
/// engine. That is all that is known: on a Mac whose only device does input and output at once,
/// macOS was seen asking for the microphone when the player started. Whether it does on a Mac with
/// separate devices has not been checked.
@MainActor public final class SpeakerPlayback {
  /// How a speech ended.
  public enum End: Sendable {
    /// It was heard to its end, or the time it takes is over.
    case played
    /// `finish` cut it short, before or after it began.
    case stopped
    /// The player could not read all of it.
    case failed
  }

  private let line: SystemAudioLine
  private let make: SystemAudioUse<any SpeechPlayer>.Make
  private var use: SystemAudioUse<any SpeechPlayer>?
  private var waiting: CheckedContinuation<End, Never>?
  private var end: End?

  package init(
    on line: SystemAudioLine = .shared, make: @escaping SystemAudioUse<any SpeechPlayer>.Make
  ) {
    self.line = line
    self.make = make
  }

  /// A WAVE file, with a meter: the watch's.
  public convenience init(wav: Data) {
    self.init {
      #if os(watchOS)
        try AVAudioSession.sharedInstance().setCategory(.playback)
      #endif
      return try SoundFilePlayer(wav: wav, metered: true)
    }
  }

  /// Seconds of the speech that have been played: 0 until the system has started it, and after it
  /// ended.
  public var position: Double { use?.device?.currentTime ?? 0 }

  /// How loud it is now, 0 to 1; 0 while nothing plays.
  public var level: Float { use?.device?.level ?? 0 }

  /// Plays the speech and returns when it ends or `finish` cuts it short. A speech whose end the
  /// system does not tell is over when it has had its duration and the time a start has, so the
  /// sentences after it are not kept waiting. `started` is told when the system has started it,
  /// and never for a speech that did not start. Throws when the system does not start it, or not in
  /// time, so a sentence is not "played" in no time.
  public func play(started: @MainActor () -> Void = {}) async throws -> End {
    if let end { return end }
    let ended: @Sendable (Bool) -> Void = { [weak self] whole in
      Task { @MainActor in self?.finish(whole ? .played : .failed) }
    }
    let use = SystemAudioUse<any SpeechPlayer>(
      on: line, orThrow: VoiceAudioError.noOutput, make: make,
      start: { player, checkWanted in
        player.prepareToPlay()
        try checkWanted()
        guard player.play(ended: ended) else { throw VoiceAudioError.noOutput }
      }, stop: { $0.stop() })
    self.use = use
    do {
      try await use.opened()
    } catch {
      if let end { return end }
      finish(.failed)
      throw error
    }
    if Task.isCancelled { finish() }
    if let end { return end }
    started()
    if let end { return end }
    let length = Duration.seconds(use.device?.duration ?? 0)
    let overdue = line.after(length + SystemAudioLine.startDeadline) { [weak self] in
      self?.finish(.played)
    }
    defer { overdue.cancel() }
    return await withCheckedContinuation { waiting = $0 }
  }

  public func finish() { finish(.stopped) }

  private func finish(_ how: End) {
    guard end == nil else { return }
    end = how
    use?.close()
    let resumed = waiting
    waiting = nil
    resumed?.resume(returning: how)
  }
}
