import Foundation

/// The install state of every on-device model of the voice loop and the voices: one
/// `DictationModelStore` (the dictation engines' own install state) for each entry of a
/// catalogue that has a model. The avatar screen draws them and the app loads the installed ones
/// at launch, so a model the person installed works in the next session without opening a screen.
@MainActor public final class VoiceModelStores {
  public enum Kind: Hashable, Sendable {
    case voice
    case activity
    case endOfTurn
  }

  private struct Key: Hashable {
    let kind: Kind
    let id: String
  }

  private let stores: [Key: DictationModelStore]

  init() { stores = [:] }

  init(
    synthesis: SpeechSynthesisRegistry, activity: VoiceActivityRegistry,
    endOfTurn: EndOfTurnRegistry
  ) {
    var made: [Key: DictationModelStore] = [:]
    for provider in synthesis.providers {
      if let model = provider.model { made[Key(kind: .voice, id: provider.id)] = .init(model) }
    }
    for provider in activity.entries {
      if let model = provider.model { made[Key(kind: .activity, id: provider.id)] = .init(model) }
    }
    for provider in endOfTurn.entries {
      if let model = provider.model { made[Key(kind: .endOfTurn, id: provider.id)] = .init(model) }
    }
    stores = made
  }

  public func store(_ kind: Kind, _ id: String) -> DictationModelStore? {
    stores[Key(kind: kind, id: id)]
  }

  /// Loads the models of `kinds` that are already on disk (all kinds when none is named). It never
  /// downloads one. A model is held in memory once loaded, so the app asks for the large ones only
  /// when something is about to use them.
  public func loadInstalled(_ kinds: Set<Kind> = [.voice, .activity, .endOfTurn]) {
    for (key, store) in stores where kinds.contains(key.kind) { store.loadIfInstalled() }
  }
}
