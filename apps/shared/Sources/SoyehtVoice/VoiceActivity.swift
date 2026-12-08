import Foundation
import SoyehtProtocol

/// The audio the voice-activity model and the end-of-turn model read: mono floats at 16 kHz, in
/// frames of 512 samples (32 ms), the size of the models' own windows (`x-clientPolicy.voice`).
public enum VoiceFrames {
  public static let sampleRate = ClientPolicy.voiceSampleRate
  public static let size = sampleRate * ClientPolicy.voiceFrameMs / 1_000

  public static var frameMs: Int { ClientPolicy.voiceFrameMs }

  /// The audio the end-of-turn model reads: the last 8 seconds of the turn.
  public static let turnWindow = ClientPolicy.voiceTurnWindowSeconds * sampleRate
  /// The turn is complete above this probability: the `threshold` of the pinned `config.json`.
  public static let endOfTurnThreshold = ClientPolicy.voiceEndOfTurnThreshold
}

/// A voice model that could not answer: not a silence, a failure the loop reports.
public enum VoiceModelError: LocalizedError, Equatable {
  case frameSize(expected: Int, got: Int)
  case prediction(String)

  /// `value` when it is a probability. A NaN or a number outside 0 to 1 is a model that went wrong,
  /// which is not a silence nor a finished turn.
  public static func probability(_ value: Double) throws -> Double {
    guard (0...1).contains(value) else {
      throw VoiceModelError.prediction("the model returned \(value), which is not a probability")
    }
    return value
  }

  public var errorDescription: String? {
    switch self {
    case .frameSize(let expected, let got):
      "The voice model reads frames of \(expected) samples and was given \(got)."
    case .prediction(let reason): "The voice model failed: \(reason)"
    }
  }
}

extension VoiceFrames {
  /// What the end-of-turn model reads of a turn: the last eight seconds, the newest audio last, with
  /// zeros in front when the turn is shorter. The Windows and Linux app pads the same way
  /// (`voice-front-end.json`, `paddedTurn`).
  public static func paddedTurn(_ audio: [Float]) -> [Float] {
    let tail = audio.suffix(turnWindow)
    return [Float](repeating: 0, count: turnWindow - tail.count) + tail
  }
}

/// A voice-activity model: how likely one frame of audio is speech. It keeps state from frame to
/// frame, so one instance serves one stream. The models of the catalogue
/// (`VoiceModelProvider`) implement it, and one needs no download: the loudness of the frame.
public protocol VoiceActivityDetecting: Sendable {
  /// The probability, 0 to 1, that `frame` (`VoiceFrames.size` samples) holds speech. A model that
  /// cannot answer throws: that is not a silence.
  func probability(of frame: [Float]) throws -> Double
  /// Forgets the stream so far.
  func reset()
}

/// An end-of-turn model: whether the person has finished what they were saying, read from the sound
/// of the end of it (its pace and its fall in pitch) rather than from a silence alone.
public protocol EndOfTurnDetecting: Sendable {
  /// `audio` is the last `VoiceFrames.turnWindow` samples or fewer of the turn, at 16 kHz. A model
  /// that cannot answer throws, and the loop ends the turn at the pause.
  func isComplete(turn audio: [Float]) async throws -> Bool
}

/// The end of turn with no model: a pause long enough (the turn machine's `silenceMs`) is the end.
public struct SilenceEndOfTurn: EndOfTurnDetecting {
  public init() {}

  public func isComplete(turn audio: [Float]) async throws -> Bool { true }
}

/// Voice activity from loudness alone: a frame is speech when it is clearly louder than the quietest
/// the room has been lately. It is the floor of the catalogue: it needs no model, and it takes any
/// loud noise for speech, which the recognizer then answers with no words.
public final class EnergyVoiceActivity: VoiceActivityDetecting, @unchecked Sendable {
  /// How many decibels above the room a frame must be to count at all, and to count fully; how much
  /// the estimate of the room rises per frame, so it follows a room that gets louder but not a
  /// person who keeps talking; and the level below which nothing is speech, whatever the room.
  /// They are `x-clientPolicy.voice`: the Windows and Linux app reads the same numbers.
  static let marginDb = ClientPolicy.voiceEnergyMarginDb
  static let spanDb = ClientPolicy.voiceEnergySpanDb
  static let riseDb = ClientPolicy.voiceEnergyRiseDb
  static let silenceDb = ClientPolicy.voiceEnergySilenceDb

  private let lock = NSLock()
  private var floorDb: Double?

  public init() {}

  public func probability(of frame: [Float]) -> Double {
    let level = Self.decibels(of: frame)
    return lock.withLock {
      let floor = min(level, (floorDb ?? level) + Self.riseDb)
      floorDb = floor
      guard level > Self.silenceDb else { return 0 }
      return min(max((level - floor - Self.marginDb) / Self.spanDb, 0), 1)
    }
  }

  public func reset() { lock.withLock { floorDb = nil } }

  static func decibels(of frame: [Float]) -> Double {
    20 * log10(max(Double(SpeechEnvelope.rms(of: frame[...])), 1e-6))
  }
}

/// How loud speech is at a moment, for what draws or drives the avatar's mouth.
public enum SpeechEnvelope {
  /// The root-mean-square of the `windowSeconds` of `samples` that start `position` seconds in,
  /// 0 to 1 for samples in -1 to 1; 0 outside the audio.
  public static func level(
    of samples: [Float], sampleRate: Int, at position: Double,
    windowSeconds: Double = ClientPolicy.voiceLevelWindowSeconds
  ) -> Float {
    guard sampleRate > 0, position >= 0, position.isFinite else { return 0 }
    let start = Int(position * Double(sampleRate))
    let end = min(samples.count, start + max(1, Int(windowSeconds * Double(sampleRate))))
    guard start < end else { return 0 }
    return rms(of: samples[start..<end])
  }

  static func rms(of samples: ArraySlice<Float>) -> Float {
    guard !samples.isEmpty else { return 0 }
    return (samples.reduce(0) { $0 + $1 * $1 } / Float(samples.count)).squareRoot()
  }
}
