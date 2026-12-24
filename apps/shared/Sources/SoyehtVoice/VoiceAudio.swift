import Foundation

package enum VoiceAudioError: LocalizedError, Equatable {
  case notRunning
  case unsupportedAudio
  case noInput
  case noOutput
  case busy(String)

  package var errorDescription: String? {
    switch self {
    case .notRunning: "The microphone is not running."
    case .unsupportedAudio: "The speech could not be played."
    case .noInput: "There is no microphone to listen with."
    case .noOutput: "There is no speaker to play the voice on."
    case .busy(let reason): reason
    }
  }
}

/// The audio a voice loop runs on: the microphone, with the system's echo cancellation, and the
/// speaker. The controller uses this interface; tests use a fake. Every call returns to the main
/// actor without waiting for the system: `start` and `play` are waited for, with a deadline.
@MainActor public protocol VoiceAudio: AnyObject {
  /// Called, once, when the audio stops by itself: a device was unplugged, a call interrupted it,
  /// the system reset its audio services. The loop ends with the reason.
  var onFailure: (@MainActor (String) -> Void)? { get set }
  /// Starts the microphone, and returns when the system has. `onSamples` gets mono samples at 16
  /// kHz, in order, from the audio thread. Throws when the system does not start it, or not in
  /// time, and `CancellationError` when `stop` or another `start` came first.
  func start(onSamples: @escaping @Sendable ([Float]) -> Void) async throws
  /// Starts the speaker alone: no microphone, so nothing is asked of the person and nothing is
  /// heard. For an avatar that reads its replies aloud while the person types.
  func startPlayback() throws
  func stop()
  /// Runs `start`, which opens a recognizer's microphone: the recognizer joins the loop's audio,
  /// beginning at `milliseconds` of the microphone's clock so the first word of a turn is not lost
  /// to the time it took to notice it. A capture that joins at any other time is not the loop's (a
  /// dictation).
  func listening(from milliseconds: Int, _ start: () throws -> Void) rethrows
  /// A capture that the loop did not start (a dictation) is joined: the loop does not take what it
  /// hears for the person's turn.
  var foreignCaptureActive: Bool { get }
  /// When, on the microphone's clock in milliseconds, the last such capture left.
  var foreignLeftAt: Int { get }
  /// Plays the speech and returns when it has been heard, or when `stopPlayback` cut it short.
  /// `started` is told when the system has started it: until then nothing is heard, and a speech
  /// the system does not start (which throws) never tells it.
  func play(_ speech: SynthesizedSpeech, started: @escaping @MainActor () -> Void) async throws
  func stopPlayback()
  /// Seconds of the speech being played that have been heard, from the audio clock; 0 while it has
  /// not started.
  var playbackPosition: Double { get }
}
