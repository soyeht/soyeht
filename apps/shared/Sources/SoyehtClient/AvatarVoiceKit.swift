import Foundation
import SoyehtAvatar
import SoyehtProtocol
import SoyehtVoice
import SoyehtWatchRelay

/// What an avatar pane needs to talk: the catalogues of the voice loop and where the faces are.
/// The app installs the catalogues once at launch, as it does the dictation engines (the ones
/// that need a third-party library live in `apps/dictation`); until then the entries that need
/// nothing installed are used (Apple's voices, loudness, a pause).
@MainActor public struct AvatarVoiceKit {
  public static var installed = AvatarVoiceKit()

  public var synthesis = SpeechSynthesisRegistry(fallback: .apple) { didSet { renewModels() } }
  public var activity = VoiceActivityRegistry(fallback: .energy) { didSet { renewModels() } }
  public var endOfTurn = EndOfTurnRegistry(fallback: .silence) { didSet { renewModels() } }
  public var recognizers = DictationEngineStore.shared
  /// The cloud providers the person added: their voices and their ears join the catalogues'.
  public var cloud: CloudSpeechStore
  /// The install state of the models of `synthesis`, `activity` and `endOfTurn`, one per model.
  public private(set) var models = VoiceModelStores()
  /// The folder of the avatars' packages, one folder per avatar (ADR 0166 section 6).
  public var faces = AvatarFaces()

  public init(cloud: CloudSpeechStore = CloudSpeechStore()) {
    self.cloud = cloud
    renewModels()
  }

  private mutating func renewModels() {
    models = VoiceModelStores(synthesis: synthesis, activity: activity, endOfTurn: endOfTurn)
  }

  /// Every text-to-speech provider the person can use: the catalogue's, then their own cloud ones.
  var speechProviders: [SpeechSynthesisProvider] { synthesis.providers + cloud.speechProviders }

  func speechProvider(id: String) -> SpeechSynthesisProvider? {
    speechProviders.first { $0.id == id }
  }

  /// Every speech engine the avatar can hear with: the dictation catalogue's, then the person's
  /// own cloud ones. Cloud engines are not dictation engines: the composer's mic and its shortcut
  /// never reach them, so a recording leaves the device only where the person chose it.
  var hearingEngines: [DictationEngine] { recognizers.registry.engines + cloud.engines }

  func hearingEngine(id: String) -> DictationEngine? { hearingEngines.first { $0.id == id } }

  /// The loop of an avatar with `binding`: the engine and the voice it names when this device
  /// can run them, else the ones the person uses everywhere, else the entries that need nothing.
  func makeLoop(binding: AvatarBinding?, voice: AvatarVoice?) -> VoiceLoopController {
    let engine = recognizer(named: binding?.hearing?.providerId)
    var options = VoiceLoopOptions()
    options.language =
      binding?.hearing?.language
      ?? engine.languageTag(for: recognizers.resolvedLanguage(for: engine).id)
    options.vocabulary = engine.usesVocabulary ? recognizers.vocabulary.phrases : []
    let (synthesizer, voiceOptions) = speech(binding: binding, voice: voice)
    options.voice = voiceOptions
    return VoiceLoopController(
      audio: VoiceAudioSession(), recognizer: { engine.make() }, synthesizer: synthesizer,
      activity: Self.best(of: activity) ?? EnergyVoiceActivity(),
      endOfTurn: Self.best(of: endOfTurn) ?? SilenceEndOfTurn(), options: options)
  }

  /// Updates a running loop with the avatar's current hearing and voice settings.
  func configure(_ loop: VoiceLoopController, binding: AvatarBinding?, voice: AvatarVoice?) {
    let engine = recognizer(named: binding?.hearing?.providerId)
    let language =
      binding?.hearing?.language
      ?? engine.languageTag(for: recognizers.resolvedLanguage(for: engine).id)
    let vocabulary = engine.usesVocabulary ? recognizers.vocabulary.phrases : []
    let (synthesizer, voiceOptions) = speech(binding: binding, voice: voice)
    loop.reconfigure(
      recognizer: { engine.make() }, language: language, vocabulary: vocabulary,
      synthesizer: synthesizer, voice: voiceOptions)
  }

  /// The voice an avatar speaks with, and what an utterance needs besides its text: the provider
  /// the voice names when this device can use it now, else the entry that needs nothing installed
  /// (with no voice ID from another provider).
  func speech(binding: AvatarBinding?, voice: AvatarVoice?) -> (
    any SpeechSynthesizing, SpeechSynthesisOptions
  ) {
    let platform = DictationPlatform.current
    if let voice, let named = speechProvider(id: voice.providerId),
      named.unavailableReason(on: platform) == nil
    {
      // The voice's model is held in memory only from the first loop that uses it.
      let store = models.store(.voice, named.id)
      store?.loadIfInstalled()
      if store.map({ $0.isReady || ($0.isInstalled && $0.phase == .preparing) }) ?? true {
        return (
          named.make(),
          SpeechSynthesisOptions(voice: voice.voiceId, language: binding?.hearing?.language)
        )
      }
    }
    return (
      synthesis.fallback.make(),
      SpeechSynthesisOptions(voice: nil, language: binding?.hearing?.language)
    )
  }

  private func recognizer(named id: String?) -> DictationEngine {
    let platform = DictationPlatform.current
    if let id, let named = hearingEngine(id: id),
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
        FileManager.default.fileExists(atPath: $0.appending(path: AvatarPackageFetch.document).path)
      }
  }
}

extension AvatarFaces: WatchFaceSource {
  public func faceFolder(for avatarId: String) -> URL? { folder(for: avatarId) }
}
