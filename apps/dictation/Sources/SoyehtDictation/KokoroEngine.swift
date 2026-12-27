import Foundation
@preconcurrency import KokoroTTS
import SoyehtClient

/// Kokoro-82M (an 82-million-parameter StyleTTS 2 model) as the FP16 CoreML bundle of
/// `aufklarer/Kokoro-82M-CoreML`, speaking English on this device. It is opt-in: it runs after a
/// one-time download that the person starts from the voice screen, and it needs no key and sends
/// nothing anywhere.
///
/// English only: its phonemes come from the pronunciation dictionaries and a small neural
/// grapheme-to-phoneme model of the bundle. The phonemizer other languages need (espeak-ng) is
/// GPL and is not linked (ADR 0149), so no other language is offered.
public enum KokoroEngine {
  /// The silence between two pieces of one text.
  private static let gap = KokoroVoices.pieceGapSeconds

  /// The model card states Apache-2.0 for the weights, the grapheme-to-phoneme models and the
  /// English dictionaries.
  static let license = ProviderLicense(
    name: "Apache-2.0", url: URL(string: "https://www.apache.org/licenses/LICENSE-2.0"),
    commercialUse: true)

  public static let provider = SpeechSynthesisProvider(
    id: "kokoro", name: "Kokoro (English)",
    summary: "Speaks English on this device, with no key and nothing sent anywhere.",
    platforms: Set(DictationPlatform.allCases),
    license: license,
    voices: { voices },
    model: DictationModelInfo(
      sizeDescription: "about 333 MB", licenseName: license.name, licenseURL: license.url,
      commercialUse: license.commercialUse == true,
      install: { report in try await KokoroModelHolder.shared.install(report: report) },
      isInstalled: { KokoroModelHolder.shared.isInstalled },
      remove: { try KokoroModelHolder.shared.remove() },
      hasFiles: { KokoroModelHolder.shared.hasFiles },
      olderCopy: KokoroModelHolder.shared.olderCopy),
    availability: availability,
    make: { KokoroSpeechSynthesizer(holder: .shared) })

  static var voices: [SpeechVoice] { KokoroVoices.all }

  /// The same rule as the other local model: an arm64 chip and, on iPhone and iPad, 6 GB.
  @Sendable static func availability() -> DictationAvailability {
    LocalModelAvailability.appleSiliconWithEnoughMemory()
  }

  /// The speech of the model for a text: one pass per piece, one after the other, with a short
  /// silence between pieces.
  struct KokoroSpeechSynthesizer: SpeechSynthesizing {
    enum Failure: LocalizedError {
      case notReady

      var errorDescription: String? { "The Kokoro voice is not ready yet." }
    }

    let holder: KokoroModelHolder

    func synthesize(_ text: String, options: SpeechSynthesisOptions) async throws
      -> SynthesizedSpeech
    {
      guard let model = try await holder.ready() else { throw Failure.notReady }
      let pieces = KokoroTextWindow.split(
        text, maxCharacters: KokoroTextWindow.limit(forSpeed: options.speed))
      guard !pieces.isEmpty else { throw SpeechSynthesisError.emptyText }
      let voice = try Self.voice(for: options, available: model.availableVoices)

      let rate = KokoroTTSModel.outputSampleRate
      let silence = [Float](repeating: 0, count: Int(gap * Double(rate)))
      var samples: [Float] = []
      for piece in pieces {
        try Task.checkCancellation()
        let heard = try await KokoroInference.render(
          piece, voice: voice, speed: Float(options.speed), in: model)
        if !samples.isEmpty { samples += silence }
        samples += heard
      }
      guard !samples.isEmpty else { throw SpeechSynthesisError.noAudio }
      return SynthesizedSpeech(samples: samples, sampleRate: rate)
    }

    /// An explicit voice always wins over the hearing language; the language check applies only
    /// when choosing the fallback English voice.
    static func voice(
      for options: SpeechSynthesisOptions, available: some Collection<String>
    ) throws -> String {
      if let id = options.voice {
        guard available.contains(id) else { throw SpeechSynthesisError.noVoice }
        return id
      }
      let fallback = KokoroVoices.all[0].id
      guard options.language.map({ $0.lowercased().hasPrefix("en") }) ?? true,
        available.contains(fallback)
      else { throw SpeechSynthesisError.noVoice }
      return fallback
    }
  }
}
