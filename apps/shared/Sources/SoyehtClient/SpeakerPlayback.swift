@preconcurrency import AVFoundation
import Foundation
import SoyehtVoice

/// What one speech is played on: in the app `AVAudioPlayer` itself, which opens the speaker. The
/// session takes the factory, so a test proves the session's rules on a player of its own and
/// needs no audio device.
@MainActor protocol SpeechPlayer: AnyObject {
  var delegate: (any AVAudioPlayerDelegate)? { get set }
  var currentTime: TimeInterval { get }
  @discardableResult func prepareToPlay() -> Bool
  func play() -> Bool
  func stop()
}

extension AVAudioPlayer: SpeechPlayer {}

/// Makes the player of one speech from its WAVE file.
typealias SpeechPlayerFactory = @MainActor (Data) throws -> any SpeechPlayer

/// One speech played by a player that opens nothing but the speaker. The audio engine of
/// `VoiceAudioSession` is the loop's microphone as much as its speaker (one engine owns both), and
/// a Mac asks for the microphone when it starts one: a person who only wants the replies read
/// aloud is not asked for it, so that mode plays through this player.
@MainActor final class SpeakerPlayback: NSObject, AVAudioPlayerDelegate {
  private let player: any SpeechPlayer
  private var continuation: CheckedContinuation<Void, Never>?
  private var finished = false

  init(_ speech: SynthesizedSpeech, makePlayer: SpeechPlayerFactory) throws {
    guard speech.sampleRate > 0, !speech.samples.isEmpty else {
      throw VoiceAudioError.unsupportedAudio
    }
    player = try makePlayer(WaveAudio.encode(speech.samples, sampleRate: speech.sampleRate))
    super.init()
    player.delegate = self
    player.prepareToPlay()
  }

  /// Seconds of the speech that have been played.
  var position: Double { player.currentTime }

  /// Plays the speech and returns when it ends or `finish` cuts it short. Throws when the system
  /// cannot start it (no output), so a sentence is not "played" in no time.
  func play() async throws {
    guard !finished else { return }
    guard player.play() else {
      finish()
      throw VoiceAudioError.noOutput
    }
    await withCheckedContinuation { continuation in
      self.continuation = continuation
    }
  }

  func finish() {
    finished = true
    player.stop()
    let waiting = continuation
    continuation = nil
    waiting?.resume()
  }

  nonisolated func audioPlayerDidFinishPlaying(_ player: AVAudioPlayer, successfully flag: Bool) {
    Task { @MainActor in self.finish() }
  }

  nonisolated func audioPlayerDecodeErrorDidOccur(_ player: AVAudioPlayer, error: (any Error)?) {
    Task { @MainActor in self.finish() }
  }
}
