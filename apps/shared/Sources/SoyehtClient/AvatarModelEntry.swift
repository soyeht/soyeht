import Foundation

/// One on-device model the avatar screen can install: a hearing engine's, a voice's, or one of the
/// two models of the voice loop (what is speech, and whether the person has finished). The list is
/// generated from the catalogues; nothing here knows a model by name.
struct AvatarModelEntry: Identifiable {
  /// What the model is for, which the screen says before its name.
  enum Role: String {
    case hearing = "Hearing"
    case voice = "Voice"
    case activity = "Voice detection"
    case endOfTurn = "Turn detection"
  }

  let id: String
  let role: Role
  let name: String
  let summary: String
  let info: DictationModelInfo
  let store: DictationModelStore
  let actions: DictationModelActions

  /// "Research use only" when the model's terms do not allow commercial use.
  var licenseLabel: String? {
    AvatarProviderRow.licenseLabel([(info.licenseName, info.commercialUse)])
  }
}

extension AvatarVoiceKit {
  /// Every model this device can run and the person can install or remove, hearing first.
  /// A model the device cannot run is not offered.
  @MainActor func modelEntries(platform: DictationPlatform) -> [AvatarModelEntry] {
    hearingModelEntries(platform: platform) + voiceModelEntries(platform: platform)
      + loopModelEntries(self.activity, kind: .activity, role: .activity, platform: platform)
      + loopModelEntries(self.endOfTurn, kind: .endOfTurn, role: .endOfTurn, platform: platform)
  }

  @MainActor private func hearingModelEntries(platform: DictationPlatform) -> [AvatarModelEntry] {
    let recognizers = recognizers
    return recognizers.registry.engines.compactMap { engine in
      guard let info = engine.model, let store = recognizers.model(for: engine),
        engine.unavailableReason(on: platform) == nil
      else { return nil }
      return AvatarModelEntry(
        id: "hearing-\(engine.id)", role: .hearing, name: engine.name, summary: engine.summary,
        info: info, store: store,
        actions: DictationModelActions(
          // Installing here never switches the dictation engine; removing and cancelling go
          // through the engine store, which drops the choice of an engine that is gone.
          install: { store.install() },
          remove: { recognizers.remove(engineID: engine.id) },
          cancel: { recognizers.cancel(engineID: engine.id) }))
    }
  }

  @MainActor private func voiceModelEntries(platform: DictationPlatform) -> [AvatarModelEntry] {
    synthesis.providers.compactMap { provider in
      guard let info = provider.model, let store = models.store(.voice, provider.id),
        provider.unavailableReason(on: platform) == nil
      else { return nil }
      return AvatarModelEntry(
        id: "voice-\(provider.id)", role: .voice, name: provider.name, summary: provider.summary,
        info: info, store: store, actions: .direct(store))
    }
  }

  @MainActor private func loopModelEntries<Made: Sendable>(
    _ registry: ProviderRegistry<VoiceModelProvider<Made>>, kind: VoiceModelStores.Kind,
    role: AvatarModelEntry.Role, platform: DictationPlatform
  ) -> [AvatarModelEntry] {
    registry.entries.compactMap { provider in
      guard let info = provider.model, let store = models.store(kind, provider.id),
        provider.unavailableReason(on: platform) == nil
      else { return nil }
      return AvatarModelEntry(
        id: "\(role.rawValue)-\(provider.id)", role: role, name: provider.name,
        summary: provider.summary, info: info, store: store, actions: .direct(store))
    }
  }
}

extension DictationModelActions {
  /// The buttons of a store nothing else wraps.
  @MainActor static func direct(_ store: DictationModelStore) -> DictationModelActions {
    DictationModelActions(
      install: { store.install() }, remove: { store.remove() }, cancel: { store.cancel() })
  }
}
