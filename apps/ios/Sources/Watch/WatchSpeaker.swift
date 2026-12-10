import AVFoundation
import Foundation
import SoyehtWatchRelay

/// Plays a sentence's WAV file on the watch's speaker, in the foreground (contract 21 section 7).
@MainActor
final class WatchSpeaker: NSObject, WatchSpeechPlayer, AVAudioPlayerDelegate {
  private var player: AVAudioPlayer?
  private var finished: CheckedContinuation<Bool, Never>?

  func play(_ wav: Data) async -> Bool {
    stop()
    do {
      try AVAudioSession.sharedInstance().setCategory(.playback)
      let made = try AVAudioPlayer(data: wav)
      made.isMeteringEnabled = true
      made.delegate = self
      guard made.play() else { return false }
      player = made
    } catch {
      watchLogger.error("speech_failed kind=audio")
      return false
    }
    return await withCheckedContinuation { finished = $0 }
  }

  func stop() {
    player?.stop()
    player = nil
    finish(false)
  }

  var position: Double { player?.currentTime ?? 0 }

  /// The loudness the mouth follows, from the player's own meter (0 to 1).
  var level: Float {
    guard let player, player.isPlaying else { return 0 }
    player.updateMeters()
    return powf(10, player.averagePower(forChannel: 0) / 20)
  }

  private func finish(_ played: Bool) {
    finished?.resume(returning: played)
    finished = nil
  }

  nonisolated func audioPlayerDidFinishPlaying(_ player: AVAudioPlayer, successfully: Bool) {
    Task { @MainActor in
      self.player = nil
      self.finish(successfully)
    }
  }
}
