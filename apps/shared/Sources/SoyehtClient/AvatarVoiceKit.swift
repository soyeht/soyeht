import Foundation
import SoyehtProtocol

/// What an avatar pane needs to talk: the catalogues of the voice loop and where the faces are.
/// The app installs the catalogues once at launch, as it does the dictation engines (the ones
/// that need a third-party library live in `apps/dictation`); until then the entries that need
/// nothing installed are used (Apple's voices, loudness, a pause).
@MainActor public struct AvatarVoiceKit {
  public static var installed = AvatarVoiceKit()

  public var synthesis = SpeechSynthesisRegistry(fallback: .apple)
  public var activity = VoiceActivityRegistry(fallback: .energy)
  public var endOfTurn = EndOfTurnRegistry(fallback: .silence)
  public var recognizers = DictationEngineStore.shared
  /// The folder of the avatars' packages, one folder per avatar (ADR 0166 section 6).
  public var faces = AvatarFaces()

  public init() {}

  /// The loop of an avatar with `binding`: the engine and the voice it names when this device
  /// can run them, else the ones the person uses everywhere, else the entries that need nothing.
  func makeLoop(binding: AvatarBinding?, voice: AvatarVoice?) -> VoiceLoopController {
    let engine = recognizer(named: binding?.hearing?.providerId)
    var options = VoiceLoopOptions()
    options.language =
      binding?.hearing?.language ?? engine.languageTag(for: recognizers.language.id)
    options.vocabulary = engine.usesVocabulary ? recognizers.vocabulary.phrases : []
    options.voice = SpeechSynthesisOptions(
      voice: voice?.voiceId, language: binding?.hearing?.language)
    let provider = voice.flatMap { synthesis.provider(id: $0.providerId) } ?? synthesis.fallback
    return VoiceLoopController(
      audio: VoiceAudioSession(), recognizer: { engine.make() }, synthesizer: provider.make(),
      activity: Self.best(of: activity) ?? EnergyVoiceActivity(),
      endOfTurn: Self.best(of: endOfTurn) ?? SilenceEndOfTurn(), options: options)
  }

  private func recognizer(named id: String?) -> DictationEngine {
    let platform = DictationPlatform.current
    if let id, let named = recognizers.registry.engine(id: id),
      named.unavailableReason(on: platform) == nil,
      recognizers.model(for: named)?.isReady ?? true
    {
      return named
    }
    return recognizers.active
  }

  /// The model the person has installed, the last one listed, or the entry that needs none.
  private static func best<Made: Sendable>(of registry: ProviderRegistry<VoiceModelProvider<Made>>)
    -> Made?
  {
    let platform = DictationPlatform.current
    let usable = registry.entries.reversed().filter { $0.unavailableReason(on: platform) == nil }
    return usable.lazy.compactMap { $0.make() }.first
  }
}

/// Where the packages of the avatars are on this device: `<root>/<avatarId>/avatar.json`. A device
/// that has none for an avatar draws the one in `<root>/fixture` when there is one, which is how a
/// face is tried before the builder (slice 9b) and the library (slice 12) put real ones there.
public struct AvatarFaces: Sendable {
  public static let fixtureName = "fixture"
  public var root: URL

  public init(root: URL = ActiveProfile.dataDirectory.appending(path: "avatar-faces")) {
    self.root = root
  }

  /// The folder of the package to draw for `avatarId`, or nil when the device has none.
  func folder(for avatarId: String) -> URL? {
    [avatarId, Self.fixtureName].lazy
      .map { root.appending(path: $0, directoryHint: .isDirectory) }
      .first {
        FileManager.default.fileExists(atPath: $0.appending(path: "avatar.json").path)
      }
  }
}
