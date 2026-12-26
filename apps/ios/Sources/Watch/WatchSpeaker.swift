import Foundation
import SoyehtVoice
import SoyehtWatchRelay

/// Plays a sentence's WAV file on the watch's speaker, in the foreground (contract 21 section 7).
/// The system's calls run where `SpeakerPlayback` puts them, never on the main actor.
@MainActor
final class WatchSpeaker: WatchSpeechPlayer {
  private var playing: SpeakerPlayback?

  func play(_ wav: Data) async -> WatchPlayback {
    stop()
    let sound = SpeakerPlayback(wav: wav)
    playing = sound
    defer { if playing === sound { playing = nil } }
    do {
      switch try await sound.play() {
      case .played: return .played
      case .stopped: return .stopped
      case .failed: return .failed
      }
    } catch {
      watchLogger.error("speech_failed kind=audio")
      return .failed
    }
  }

  func stop() {
    playing?.finish()
    playing = nil
  }

  var position: Double { playing?.position ?? 0 }

  /// The loudness the mouth follows, from the player's own meter (0 to 1).
  var level: Float { playing?.level ?? 0 }
}
