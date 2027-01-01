import CoreGraphics
import Foundation
import Observation
import SoyehtProtocol
import SoyehtVoice
import SoyehtWatchRelay

/// The avatar screen of one workspace (ADR 0166 section 3): which avatar it has, what the avatar
/// thinks with, how it hears and speaks, its name and its persona. The Mac sheet and the phone's
/// screen draw this model and change nothing themselves; the rules, the defaults and the calls
/// are here, where `swift test` covers them.
///
/// The choices are a draft. Nothing reaches the engine until `save`, which gives the workspace the
/// avatar with `avatar.assign` and then renames the avatar when the name changed.
@MainActor @Observable public final class AvatarSettingsModel {
  public let workspaceId: String
  /// Adding a picture to the library, which is a step of its own: the library is global and a
  /// picture is heavy, so it is added at once and not with the rest.
  public let intake: AvatarPictureIntake
  public let voiceTest: AvatarVoiceTest
  /// Making the avatar's face: the image provider, its key, the face models and the button.
  @ObservationIgnored public private(set) lazy var face = AvatarFaceModel(
    client: client, selectedAvatar: { [unowned self] in self.selectedAvatar })
  /// Why the last save or addition did not happen, or what the screen could not do.
  public private(set) var failure: String?
  public private(set) var isSaving = false

  var draft: AvatarSettingsDraft {
    // What went wrong was about the draft that was sent.
    didSet { if draft != oldValue { failure = nil } }
  }
  private var saved: AvatarSettingsDraft
  private var savedRevision: String
  @ObservationIgnored private var watchingHarnesses = false
  @ObservationIgnored let client: EngineClient
  @ObservationIgnored private let kit: AvatarVoiceKit
  @ObservationIgnored private let cache: AvatarPictureCache
  /// The languages whose voice a new choice starts from, most wanted first.
  @ObservationIgnored private let languages: [String]

  public init(
    client: EngineClient, workspaceId: String, kit: AvatarVoiceKit = .installed,
    makeAudio: @escaping @MainActor () -> any VoiceAudio = { VoiceAudioSession() },
    cache: AvatarPictureCache = AvatarPictureCache(),
    languages: [String] = SpeechVoiceDefault.systemLanguages()
  ) {
    self.client = client
    self.workspaceId = workspaceId
    self.kit = kit
    self.languages = languages
    self.cache = cache
    intake = AvatarPictureIntake(client: client, cache: cache)
    voiceTest = AvatarVoiceTest(makeAudio: makeAudio)
    kit.models.loadInstalled()
    let start = Self.startingDraft(
      client: client, workspaceId: workspaceId, kit: kit, languages: languages)
    draft = start.draft
    saved = start.draft
    savedRevision = start.revision
    watchHarnesses()
  }

  // MARK: What the person chose

  /// The workspace already has an avatar: the screen changes it instead of giving one.
  public var hasBinding: Bool { client.avatars.binding(for: workspaceId) != nil }

  public var avatars: [Avatar] { client.avatars.avatars }
  public var selectedAvatarId: String? { draft.avatarId.isEmpty ? nil : draft.avatarId }
  public var selectedAvatar: Avatar? { client.avatars.avatar(draft.avatarId) }

  /// The picture this device keeps of `avatar`, or nil (the picker draws its initial).
  public func face(of avatar: Avatar) -> CGImage? { cache.face(for: avatar.avatarId) }

  /// The cloud providers the person added on this device, which the lists below offer too.
  public var cloud: CloudSpeechStore { kit.cloud }

  public func select(_ avatar: Avatar) {
    guard !isSaving, avatar.avatarId != draft.avatarId else { return }
    draft.avatarId = avatar.avatarId
    draft.editedName = nil
    // An avatar that has a voice of its own brings it to a workspace that chose none yet.
    if !hasBinding, let voice = avatar.voice, usable(voiceRow: voice.providerId) {
      draft.voiceProvider = voice.providerId
      draft.voiceId = voice.voiceId
    }
  }

  /// The avatar's name as typed, else as the library has it.
  public var name: String {
    get { draft.editedName ?? selectedAvatar?.name ?? "" }
    set {
      guard !isSaving else { return }
      draft.editedName = newValue == selectedAvatar?.name ? nil : newValue
    }
  }

  public var persona: String {
    get { draft.persona }
    set { if !isSaving { draft.persona = newValue } }
  }

  public var personaIsSuggestion: Bool { draft.persona == AvatarSettingsText.personaSuggestion }

  public func useSuggestedPersona() {
    if !isSaving { draft.persona = AvatarSettingsText.personaSuggestion }
  }

  // MARK: The agent

  /// The agents the avatar can think with: installed, and able to start.
  public var harnesses: [HarnessInfo] {
    HarnessPickerModel.layout(client.harnesses).sections.flatMap(\.items).filter(\.available)
  }

  public var harnessId: String { draft.harness }
  public var harnessName: String? { client.harness(id: draft.harness)?.name }

  public func chooseHarness(_ id: String) {
    guard !isSaving else { return }
    draft.chooseHarness(id)
    refreshCatalogue()
  }

  public var models: [ModelInfo] { client.agentCatalogues[draft.harness]?.models ?? [] }
  public var modelId: String {
    get { draft.model }
    set { if !isSaving { draft.model = newValue } }
  }
  public var modelName: String? {
    guard !draft.model.isEmpty else { return nil }
    return models.first { $0.id == draft.model }?.name ?? draft.model
  }

  public var efforts: [ConfigChoice] { client.effortOption(harness: draft.harness)?.options ?? [] }
  public var effortId: String {
    get { draft.effort }
    set { if !isSaving { draft.effort = newValue } }
  }
  public var effortName: String? {
    guard !draft.effort.isEmpty else { return nil }
    return efforts.first { $0.value == draft.effort }?.name ?? draft.effort
  }

  /// Asks for what the screen draws from the engine: the harnesses, and the models of the chosen
  /// one. Called when the screen opens.
  public func refresh() {
    if client.harnesses.isEmpty { client.refreshHarnesses() }
    settleDefaults()
    refreshCatalogue()
  }

  private func settleDefaults() {
    guard draft.harness.isEmpty, !hasBinding else { return }
    guard
      let id = HarnessPickerModel.defaultHarness(
        in: client.harnesses, preferredId: client.preferredHarnessId)?.id
    else {
      watchHarnesses()
      return
    }
    draft.harness = id
    saved.harness = id
    refreshCatalogue()
  }

  private func watchHarnesses() {
    guard !watchingHarnesses, draft.harness.isEmpty, !hasBinding else { return }
    watchingHarnesses = true
    withObservationTracking {
      _ = (client.harnesses, client.preferredHarnessId)
    } onChange: { [weak self] in
      Task { @MainActor in
        guard let self else { return }
        self.watchingHarnesses = false
        self.settleDefaults()
      }
    }
  }

  private func refreshCatalogue() {
    guard !draft.harness.isEmpty, client.agentCatalogues[draft.harness] == nil else { return }
    client.refreshCatalogue(harness: draft.harness)
  }

  // MARK: Hearing

  /// Every engine the avatar can hear with, each with what it still needs.
  public var hearingRows: [AvatarProviderRow] {
    AvatarProviderRow.hearing(kit, platform: .current)
  }

  /// What the picker offers: the engines that work on this device now (an installed model, a
  /// cloud provider with its key, Apple's speech), and the one chosen, so the person sees why a
  /// choice that stopped working blocks Save. An engine that is only missing an install is
  /// offered by the models list, and one this device cannot run is not offered at all.
  public var hearingChoices: [AvatarProviderRow] {
    choices(of: hearingRows, chosen: draft.hearingProvider)
  }
  public var hearingId: String { draft.hearingProvider }

  public func chooseHearing(_ id: String) {
    guard !isSaving, row(of: hearingRows, id)?.isUsable == true, id != draft.hearingProvider else {
      return
    }
    draft.hearingProvider = id
    draft.hearingLanguage = DictationLanguage.system.id
  }

  public var hearingLanguages: [DictationLanguage] { hearingEngine?.languages ?? [] }
  public var hearingLanguage: DictationLanguage {
    hearingLanguages.first { $0.id == draft.hearingLanguage } ?? .system
  }
  public func chooseHearingLanguage(_ language: DictationLanguage) {
    if !isSaving { draft.hearingLanguage = language.id }
  }

  private var hearingEngine: DictationEngine? { kit.hearingEngine(id: draft.hearingProvider) }

  /// The language tag to send: the engine's tag when known, else the workspace's own tag so saving
  /// on a device without that provider does not clear it.
  private var hearingLanguageTag: String? {
    if let hearingEngine { return hearingEngine.languageTag(for: draft.hearingLanguage) }
    return draft.hearingLanguage.isEmpty || draft.hearingLanguage == DictationLanguage.system.id
      ? nil : draft.hearingLanguage
  }

  // MARK: Voice

  /// Every voice provider, each with what it still needs.
  public var voiceRows: [AvatarProviderRow] { AvatarProviderRow.voices(kit, platform: .current) }

  /// What the picker offers: see `hearingChoices`.
  public var voiceChoices: [AvatarProviderRow] {
    choices(of: voiceRows, chosen: draft.voiceProvider)
  }
  public var voiceProviderId: String { draft.voiceProvider }

  public func chooseVoiceProvider(_ id: String) {
    guard !isSaving, row(of: voiceRows, id)?.isUsable == true, id != draft.voiceProvider else {
      return
    }
    draft.voiceProvider = id
    draft.voiceId = SpeechVoiceDefault.voice(in: voices(of: id), languages: languages)?.id ?? ""
  }

  /// The on-device models the person can install or remove, for the models list.
  var modelEntries: [AvatarModelEntry] { kit.modelEntries(platform: .current) }

  /// The voices of the chosen provider, read when asked: a provider lists what the device has.
  public var voices: [SpeechVoice] { voices(of: draft.voiceProvider) }
  public var voiceId: String {
    get { draft.voiceId }
    set { if !isSaving { draft.voiceId = newValue } }
  }
  public var voiceName: String? {
    guard !draft.voiceId.isEmpty else { return nil }
    return voices.first { $0.id == draft.voiceId }?.name ?? draft.voiceId
  }

  private func voices(of providerId: String) -> [SpeechVoice] {
    kit.speechProvider(id: providerId)?.voices() ?? []
  }

  /// The usable rows, and the chosen provider whatever its state: one this device knows keeps its
  /// reason, one it does not know (set up on another device) is a row of its own.
  private func choices(of rows: [AvatarProviderRow], chosen: String) -> [AvatarProviderRow] {
    var offered = rows.filter { $0.isUsable || $0.id == chosen }
    if !chosen.isEmpty, !rows.contains(where: { $0.id == chosen }) {
      offered.append(.elsewhere(id: chosen))
    }
    return offered
  }

  private func usable(voiceRow id: String) -> Bool { row(of: voiceRows, id)?.isUsable == true }

  private func row(of rows: [AvatarProviderRow], _ id: String) -> AvatarProviderRow? {
    rows.first { $0.id == id }
  }

  /// Speaks a sample line with the chosen voice, or stops it when it is speaking.
  public func toggleVoiceTest() {
    if voiceTest.isSpeaking {
      voiceTest.stop()
      return
    }
    guard let provider = kit.speechProvider(id: draft.voiceProvider),
      usable(voiceRow: provider.id)
    else {
      voiceTest.fail(AvatarSettingsText.voiceTestNotReady)
      return
    }
    voiceTest.toggle(
      speaking: AvatarSettingsText.sample(name: name.trimmingCharacters(in: .whitespaces)),
      with: provider.make(),
      options: SpeechSynthesisOptions(
        voice: draft.voiceId.isEmpty ? nil : draft.voiceId,
        language: hearingLanguageTag))
  }

  // MARK: Saving

  /// What stops the workspace from getting this avatar, or nil when it can.
  public var blocker: AvatarSettingsBlocker? {
    if draft.avatarId.isEmpty || selectedAvatar == nil { return .noAvatar }
    let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
    if trimmed.isEmpty { return .nameBlank }
    if WatchText.length(trimmed) > ProtocolLimits.avatarNameChars { return .nameTooLong }
    if draft.harness.isEmpty { return .noAgent }
    if client.harness(id: draft.harness)?.available != true { return .agentNotReady }
    if WatchText.length(draft.persona) > ProtocolLimits.avatarPersonaChars {
      return .personaTooLong
    }
    // A provider this device does not know is another device's: it is not this device's to
    // block on, and saving keeps it as it is.
    if let hearing = row(of: hearingRows, draft.hearingProvider), !hearing.isUsable {
      return .hearingNotReady
    }
    if let voice = row(of: voiceRows, draft.voiceProvider),
      !voice.isUsable || draft.voiceId.isEmpty
    {
      return .voiceNotReady
    }
    return nil
  }

  /// There is something to save: the draft differs from what the workspace has.
  public var hasChanges: Bool {
    var current = draft
    // Another window gave the avatar the name that was typed here.
    if current.editedName == selectedAvatar?.name { current.editedName = nil }
    return current != saved
  }

  /// What the bar under the screen says: no engine, what stops Save, or the last failure.
  public var statusText: String? {
    if !client.connected { return PaneMenuAvailability.waitsForEngine }
    return blocker?.explanation ?? failure
  }

  public var canSave: Bool { blocker == nil && hasChanges && !isSaving && client.connected }

  /// Gives the workspace the avatar and its settings, then renames the avatar when its name
  /// changed. Returns whether it all happened; when not, `failure` says why and the draft stays.
  public func save() async -> Bool {
    guard canSave, let avatar = selectedAvatar else { return false }
    isSaving = true
    failure = nil
    defer { isSaving = false }
    let typed = name.trimmingCharacters(in: .whitespacesAndNewlines)
    let keptName = draft.editedName
    let binding: AvatarBinding
    do {
      binding = try await client.avatars.assign(
        draft.assignment(workspaceId: workspaceId, languageTag: hearingLanguageTag),
        baseRevision: savedRevision, through: client)
    } catch let error as ClientFailure {
      if case .remote(let kind, _, _) = error, kind == ErrorKind.stale_version.rawValue {
        let refused = savedRevision
        var unread: String?
        do {
          try await client.avatars.refresh(from: client)
        } catch {
          unread = error.localizedDescription
        }
        mergeWithWhatTheEngineHas()
        if let unread, savedRevision == refused {
          failure = unread
        } else if !hasChanges {
          return true
        } else if blocker == nil {
          failure = AvatarSettingsText.staleVersion
        }
      } else {
        failure = error.localizedDescription
      }
      return false
    } catch {
      failure = error.localizedDescription
      return false
    }
    saved = AvatarSettingsDraft(binding: binding)
    savedRevision = binding.revision
    if typed != avatar.name {
      do {
        _ = try await client.avatars.rename(avatar.avatarId, to: typed, through: client)
      } catch {
        draft = saved
        draft.editedName = keptName
        failure =
          "The settings were saved, but the avatar could not be renamed: "
          + error.localizedDescription
        return false
      }
    }
    draft = saved
    return true
  }

  /// Adds the picture chosen in `intake` and chooses it for this workspace.
  public func addPicture() async {
    guard !isSaving, let created = await intake.add() else { return }
    select(created)
  }

  /// Takes what the engine has for fields the person did not touch and keeps their edits.
  private func mergeWithWhatTheEngineHas() {
    let current = Self.startingDraft(
      client: client, workspaceId: workspaceId, kit: kit, languages: languages)
    draft = draft.merged(base: saved, remote: current.draft)
    saved = current.draft
    savedRevision = current.revision
    refreshCatalogue()
  }

  /// The draft a screen opens with: the workspace's binding, or the choices a workspace with no
  /// avatar starts from (the dictation engine in use, the device's own voice, the preferred
  /// agent, and the persona the screen suggests).
  private static func startingDraft(
    client: EngineClient, workspaceId: String, kit: AvatarVoiceKit, languages: [String]
  ) -> (draft: AvatarSettingsDraft, revision: String) {
    if let binding = client.avatars.binding(for: workspaceId) {
      return (AvatarSettingsDraft(binding: binding), binding.revision)
    }
    var start = AvatarSettingsDraft()
    start.harness =
      HarnessPickerModel.defaultHarness(
        in: client.harnesses, preferredId: client.preferredHarnessId)?.id ?? ""
    start.hearingProvider = kit.recognizers.active.id
    let provider = kit.synthesis.fallback
    start.voiceProvider = provider.id
    start.voiceId =
      SpeechVoiceDefault.voice(in: provider.voices(), languages: languages)?.id ?? ""
    start.persona = AvatarSettingsText.personaSuggestion
    return (start, AvatarAssignment.noRevision)
  }
}
