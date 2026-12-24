@preconcurrency import AVFoundation
import Foundation

/// What one speech is played on. The system can hold every call that prepares, starts or stops it,
/// so those are `SystemAudio`'s. `SpeakerPlayback` takes a closure that makes one: a test proves the
/// rules on a player of its own and needs no audio device.
@SystemAudio package protocol SpeechPlayer: AnyObject, Sendable {
  /// Seconds of the speech that have been played. Read by the main actor, and only between the
  /// return of `play` and the request to stop: a player answers this under the lock that a start
  /// or a stop holds while it waits for the system.
  nonisolated var currentTime: TimeInterval { get }
  /// How loud the player is, 0 to 1, read as `currentTime` is.
  nonisolated var level: Float { get }
  /// Seconds of the whole speech, known when the player is made.
  nonisolated var duration: TimeInterval { get }
  @discardableResult func prepareToPlay() -> Bool
  /// Starts the speech; false when the system cannot. `ended` is told, from any thread, when the
  /// speech is over, and whether it was whole.
  func play(ended: @escaping @Sendable (Bool) -> Void) -> Bool
  func stop()
}

extension SpeechPlayer {
  package nonisolated var level: Float { 0 }
}

/// A WAVE file on the system's player, which opens the speaker and no audio engine.
@SystemAudio package final class SoundFilePlayer: SpeechPlayer {
  /// The Mac's SDK does not mark `AVAudioPlayer` as `Sendable` (the iPhone's does). It is made,
  /// prepared, started and stopped on `SystemAudio` only; the main actor reads its clock and its
  /// meter, only between a start and a stop (`SpeakerPlayback`), and the player takes a lock of its
  /// own in each of those calls.
  nonisolated(unsafe) private let player: AVAudioPlayer
  package nonisolated let duration: TimeInterval
  /// The player holds its delegate weakly.
  private var end: SoundEnd?

  package init(wav: Data, metered: Bool = false) throws {
    player = try AVAudioPlayer(data: wav)
    duration = player.duration
    player.isMeteringEnabled = metered
  }

  package nonisolated var currentTime: TimeInterval { player.currentTime }

  package nonisolated var level: Float {
    guard player.isPlaying else { return 0 }
    player.updateMeters()
    return powf(10, player.averagePower(forChannel: 0) / 20)
  }

  package func prepareToPlay() -> Bool { player.prepareToPlay() }

  package func play(ended: @escaping @Sendable (Bool) -> Void) -> Bool {
    let end = SoundEnd(ended)
    self.end = end
    player.delegate = end
    return player.play()
  }

  package func stop() { player.stop() }
}

/// The end of a sound, from whichever thread the system tells it on.
@MainActor private final class SoundEnd: NSObject, AVAudioPlayerDelegate {
  private let ended: @Sendable (Bool) -> Void

  nonisolated init(_ ended: @escaping @Sendable (Bool) -> Void) {
    self.ended = ended
    super.init()
  }

  nonisolated func audioPlayerDidFinishPlaying(_ player: AVAudioPlayer, successfully whole: Bool) {
    ended(whole)
  }

  nonisolated func audioPlayerDecodeErrorDidOccur(_ player: AVAudioPlayer, error: (any Error)?) {
    ended(false)
  }
}
