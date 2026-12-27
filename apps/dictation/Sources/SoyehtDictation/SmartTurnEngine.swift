import CoreML
import Foundation
import SoyehtClient

/// Smart Turn v3.2 as the CoreML model of `aufklarer/Smart-Turn-v3.2-CoreML`: from the last eight
/// seconds of the person's turn, the probability that they have finished, read from the sound of it
/// (pace and fall in pitch) in 23 languages. It is opt-in, after a one-time download the person
/// starts, and it sends nothing anywhere.
public enum SmartTurnEngine {
  /// The repository's `LICENSE` and the model card state BSD-2-Clause for the weights.
  static let license = ProviderLicense(
    name: "BSD-2-Clause", url: URL(string: "https://opensource.org/license/bsd-2-clause"),
    commercialUse: true)

  public static let provider = EndOfTurnProvider(
    id: "smart-turn", name: "Smart Turn",
    summary:
      "Tells a pause to think from the end of a turn, on this device. Nothing is sent anywhere.",
    platforms: Set(DictationPlatform.allCases),
    license: license,
    model: DictationModelInfo(
      sizeDescription: "about 17 MB", licenseName: license.name, licenseURL: license.url,
      commercialUse: license.commercialUse == true,
      install: { report in try await SmartTurnModelHolder.shared.install(report: report) },
      isInstalled: { SmartTurnModelHolder.shared.isInstalled },
      remove: { try SmartTurnModelHolder.shared.remove() },
      hasFiles: { SmartTurnModelHolder.shared.hasFiles },
      olderCopy: SmartTurnModelHolder.shared.olderCopy),
    availability: { LocalModelAvailability.appleSiliconWithEnoughMemory() },
    make: { SmartTurnModelHolder.shared.current.map(SmartTurnEndOfTurn.init) })
}

/// The Smart Turn model: its files on disk and the copy loaded in this process, like Kokoro's.
final class SmartTurnModelHolder: LocalModelHolder<MLModel>, @unchecked Sendable {
  static let shared = SmartTurnModelHolder()

  private static let compiledModel = "smart_turn.mlmodelc"

  init(
    location: ModelCacheLocation = ModelCacheLocation(modelId: PinnedModel.smartTurn.repository)
  ) {
    super.init(location: location) { installed, directory, report in
      try await PinnedDownload.loadCompiled(
        .smartTurn, compiled: Self.compiledModel, in: directory, installed: installed,
        report: report)
    }
  }
}

/// The end-of-turn check of one turn.
final class SmartTurnEndOfTurn: EndOfTurnDetecting, @unchecked Sendable {
  /// The model's window: eight seconds at 16 kHz, with the newest audio last.
  static let window = VoiceFrames.turnWindow
  /// The turn is complete above this probability: the `threshold` of the pinned `config.json`.
  static let threshold = VoiceFrames.endOfTurnThreshold

  private static let queue = DispatchQueue(label: "com.soyeht.voice.smartturn")
  private let model: MLModel

  init(_ model: MLModel) { self.model = model }

  /// A model that fails to answer throws: the loop then ends the turn at the pause and reports it.
  func isComplete(turn audio: [Float]) async throws -> Bool {
    try await probability(of: audio) > Self.threshold
  }

  private func probability(of audio: [Float]) async throws -> Double {
    try await withCheckedThrowingContinuation { continuation in
      Self.queue.async { [model] in
        continuation.resume(with: Result { try Self.run(model, on: audio) })
      }
    }
  }

  /// What the model reads: the last eight seconds of the turn, the newest audio last, with zeros in
  /// front when the turn is shorter.
  static func padded(_ audio: [Float]) -> [Float] { VoiceFrames.paddedTurn(audio) }

  static func run(_ model: MLModel, on audio: [Float]) throws -> Double {
    let input = try MLMultiArray(shape: [1, NSNumber(value: window)], dataType: .float32)
    let samples = padded(audio)
    input.withUnsafeMutableBytes { raw, _ in
      raw.bindMemory(to: Float.self).update(fromContentsOf: samples)
    }
    let output = try model.prediction(
      from: MLDictionaryFeatureProvider(dictionary: ["audio": MLFeatureValue(multiArray: input)]))
    guard let result = output.featureValue(for: "probability")?.multiArrayValue else {
      throw VoiceModelError.prediction("the model returned no probability")
    }
    return try VoiceModelError.probability(result[0].doubleValue)
  }
}
