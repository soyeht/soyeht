import AVFoundation
import Foundation
import SoyehtWatchRelay

/// Plays a sentence's WAV file on the watch's speaker, in the foreground (contract 21 section 7).
@MainActor
final class WatchSpeaker: NSObject, WatchSpeechPlayer, AVAudioPlayerDelegate {
  private var player: AVAudioPlayer?
  private var finished: CheckedContinuation<WatchPlayback, Never>?

  func play(_ wav: Data) async -> WatchPlayback {
    stop()
    do {
      try AVAudioSession.sharedInstance().setCategory(.playback)
      let made = try AVAudioPlayer(data: wav)
      made.isMeteringEnabled = true
      made.delegate = self
      guard made.play() else {
        watchLogger.error("speech_failed kind=audio")
        return .failed
      }
      player = made
    } catch {
      watchLogger.error("speech_failed kind=audio")
      return .failed
    }
    return await withCheckedContinuation { finished = $0 }
  }

  func stop() {
    player?.stop()
    player = nil
    finish(.stopped)
  }

  var position: Double { player?.currentTime ?? 0 }

  /// The loudness the mouth follows, from the player's own meter (0 to 1).
  var level: Float {
    guard let player, player.isPlaying else { return 0 }
    player.updateMeters()
    return powf(10, player.averagePower(forChannel: 0) / 20)
  }

  private func finish(_ outcome: WatchPlayback) {
    finished?.resume(returning: outcome)
    finished = nil
  }

  /// The end of the player that plays now. A callback of one that was stopped (and replaced) is
  /// not the new one's end.
  private func ended(_ id: ObjectIdentifier, _ outcome: WatchPlayback) {
    guard let current = player, ObjectIdentifier(current) == id else { return }
    player = nil
    finish(outcome)
  }

  nonisolated func audioPlayerDidFinishPlaying(_ player: AVAudioPlayer, successfully: Bool) {
    let id = ObjectIdentifier(player)
    Task { @MainActor in self.ended(id, successfully ? .played : .failed) }
  }

  nonisolated func audioPlayerDecodeErrorDidOccur(_ player: AVAudioPlayer, error: (any Error)?) {
    let id = ObjectIdentifier(player)
    Task { @MainActor in self.ended(id, .failed) }
  }
}
