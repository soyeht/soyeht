import Foundation
import SoyehtProtocol
import SoyehtVoice
import Testing

@testable import SoyehtClient

// MARK: - Fixtures

/// A model on a fake disk. `install` counts the downloads and waits until it is cancelled when
/// `hold` is set, which is how a download that the person stops looks to the store.
private final class FakeModel: @unchecked Sendable {
  private let lock = NSLock()
  private var state = (installed: false, runs: 0, removedOnce: false)
  let hold: Bool
  let failing: Bool

  init(installed: Bool = false, hold: Bool = false, failing: Bool = false) {
    state.installed = installed
    self.hold = hold
    self.failing = failing
  }

  /// `remove` ran: a Retry started from nothing.
  var removed: Bool { lock.withLock { state.removedOnce } }

  var runs: Int { lock.withLock { state.runs } }
  var installed: Bool { lock.withLock { state.installed } }

  var info: DictationModelInfo {
    DictationModelInfo(
      sizeDescription: "about 5 MB", licenseName: "MIT", commercialUse: true,
      install: { report in
        if self.failing && self.lock.withLock({ !self.state.removedOnce }) {
          throw CloudSpeechError.badResponse
        }
        let held = self.lock.withLock { () -> (Bool, Bool) in
          self.state.runs += 1
          return (self.hold, self.state.installed)
        }
        if held.0 {
          report(held.1 ? .preparing : .downloading(0.4))
          // Only the person's cancel ends a held load: longer than any run of the suite.
          try await Task.sleep(for: .seconds(3600))
        }
        self.lock.withLock { self.state.installed = true }
      },
      isInstalled: { self.lock.withLock { self.state.installed } },
      remove: {
        self.lock.withLock {
          self.state.installed = false
          self.state.removedOnce = true
        }
      })
  }
}

private struct Hush: SpeechSynthesizing {
  func synthesize(_ text: String, options: SpeechSynthesisOptions) async throws
    -> SynthesizedSpeech
  { SynthesizedSpeech(samples: [0.1, 0.2], sampleRate: 8_000) }
}

private func voice(_ id: String, model: FakeModel? = nil) -> SpeechSynthesisProvider {
  SpeechSynthesisProvider(
    id: id, name: "Voice \(id)", summary: "Speaks \(id)",
    platforms: Set(DictationPlatform.allCases),
    license: ProviderLicense(name: "MIT", commercialUse: true),
    voices: { [SpeechVoice(id: "\(id)-1", name: "One", language: "en-US")] },
    model: model?.info, make: { Hush() })
}

private func turnModel(_ model: FakeModel) -> EndOfTurnProvider {
  EndOfTurnProvider(
    id: "turns", name: "Turns", summary: "Knows when you finished",
    platforms: Set(DictationPlatform.allCases),
    license: ProviderLicense(name: "BSD-2-Clause", commercialUse: true), model: model.info,
    make: { SilenceEndOfTurn() })
}

@MainActor private func listener(_ model: FakeModel) -> DictationEngine {
  DictationEngine(
    id: "listener", name: "Listener", badge: "L", summary: "Hears on this device",
    platforms: Set(DictationPlatform.allCases), languages: [.system], model: model.info,
    make: { LoopFakeRecognizer() })
}

@MainActor private struct Setup {
  let model: AvatarSettingsModel
  let kit: AvatarVoiceKit
  let vault: MemoryProviderKeyVault
  let defaults: UserDefaults
  let audio = FakeAudio()

  init(
    voices: [SpeechSynthesisProvider] = [], listeners: [DictationEngine] = [],
    turns: [EndOfTurnProvider] = [],
    transport: any SpeechHTTPTransport = FakeSpeechTransport {
      _ in (200, Data())
    }
  ) {
    defaults = scratchDefaults("voice-setup")
    vault = MemoryProviderKeyVault()
    let cloud = CloudSpeechStore(defaults: defaults, vault: vault, transport: transport)
    var kit = AvatarVoiceKit(cloud: cloud)
    kit.synthesis = SpeechSynthesisRegistry(fallback: voice("apple"), others: voices)
    kit.endOfTurn = EndOfTurnRegistry(fallback: .silence, others: turns)
    kit.recognizers = DictationEngineStore(
      registry: DictationEngineRegistry(fallback: .apple, others: listeners), defaults: defaults,
      platform: .mac)
    self.kit = kit
    let client = EngineClient(socket: "/tmp/voice-setup.sock")
    client.connected = true
    let audio = self.audio
    model = AvatarSettingsModel(
      client: client, workspaceId: "w", kit: kit, makeAudio: { audio },
      cache: AvatarPictureCache(
        root: FileManager.default.temporaryDirectory.appending(
          path: "voice-setup-\(UUID().uuidString)")),
      languages: ["en-US"])
  }
}

private func form(
  key: String = "sk-test-0123456789", address: String = "https://speech.example.com/v1"
) -> CloudSpeechForm {
  var form = CloudSpeechForm()
  form.name = "My Provider"
  form.address = address
  form.hearingModel = "listen-1"
  form.speechModel = "speak-1"
  form.voices = "river, stone,\nriver"
  form.key = key
  return form
}

// MARK: - The install step

@MainActor @Test func nothingDownloadsUntilInstallAndAnInstalledModelLoadsWithoutBeingFetched()
  async
{
  let fresh = FakeModel()
  let kept = FakeModel(installed: true)
  let setup = Setup(
    voices: [voice("fresh", model: fresh), voice("kept", model: kept)])
  await settle(until: { setup.kit.models.store(.voice, "kept")?.isReady == true })

  #expect(fresh.runs == 0)
  #expect(setup.kit.models.store(.voice, "kept")?.isReady == true && kept.runs == 1)
  let ids = setup.model.modelEntries.map(\.id)
  #expect(ids == ["voice-fresh", "voice-kept"])
  #expect(setup.model.modelEntries[0].info.sizeDescription == "about 5 MB")

  setup.model.modelEntries[0].actions.install()
  await settle(until: { fresh.installed })
  #expect(fresh.runs == 1)
}

@MainActor @Test func aDownloadTheUserStopsIsNotAFailureAndInstallStartsAgain() async {
  let held = FakeModel(hold: true)
  let store = DictationModelStore(held.info)
  store.install()
  await settle(until: { store.phase == .downloading(0.4) })
  #expect(store.phase == .downloading(0.4))

  store.cancel()
  #expect(store.phase == .notInstalled && !store.isInstalled)
  // The cancelled run's own ending never reports over the next state.
  for _ in 0..<50 { await Task.yield() }
  #expect(store.phase == .notInstalled)

  store.install()
  await settle(until: { store.phase == .downloading(0.4) })
  #expect(store.phase == .downloading(0.4) && held.runs == 2)
  store.cancel()
}

@MainActor @Test func theModelsListHasEveryKindAndRemovingOneTakesItOutOfThePickers() async {
  let hearing = FakeModel(installed: true)
  let speech = FakeModel(installed: true)
  let turns = FakeModel()
  let setup = Setup(
    voices: [voice("kokoro", model: speech)], listeners: [listener(hearing)],
    turns: [turnModel(turns)])
  await settle(until: { setup.model.voiceChoices.count == 2 })

  #expect(
    setup.model.modelEntries.map(\.role) == [.hearing, .voice, .endOfTurn])
  #expect(setup.model.voiceChoices.map(\.id) == ["apple", "kokoro"])

  setup.model.chooseVoiceProvider("kokoro")
  #expect(setup.model.voiceProviderId == "kokoro")
  let entry = setup.model.modelEntries[1]
  entry.actions.remove()
  #expect(!speech.installed)
  // The one chosen stays on the list so Save says why it is blocked; it cannot be chosen again.
  #expect(setup.model.voiceChoices.map(\.id) == ["apple", "kokoro"])
  #expect(setup.model.voiceRows.last?.needsModel == true)
  #expect(setup.model.blocker == .noAvatar)
  setup.model.chooseVoiceProvider("apple")
  #expect(setup.model.voiceChoices.map(\.id) == ["apple"])
}

@MainActor @Test func aModelThatFailsToLoadIsNotOfferedAndTheRowSaysItIsNotReady() async {
  let broken = FakeModel(installed: true, failing: true)
  let setup = Setup(voices: [voice("broken", model: broken)])
  let store = setup.kit.models.store(.voice, "broken")
  await settle(until: { if case .failed = store?.phase { true } else { false } })

  #expect(!(store?.isReady ?? true) && store?.isInstalled == true)
  #expect(setup.model.voiceRows.last?.needsModel == true)
  #expect(setup.model.voiceChoices.map(\.id) == ["apple"])
  setup.model.chooseVoiceProvider("broken")
  #expect(setup.model.voiceProviderId == "apple")
  // Retry starts from nothing: files that are gone would fail an offline load every time.
  store?.install()
  await settle(until: { broken.removed })
  #expect(broken.removed)
}

@MainActor @Test func onlyTheModelsOfTheKindsAskedForLoad() async {
  let speech = FakeModel(installed: true)
  let turns = FakeModel(installed: true)
  let setup = Setup(voices: [voice("kokoro", model: speech)], turns: [turnModel(turns)])
  await settle(until: { setup.kit.models.store(.voice, "kokoro")?.isReady == true })
  // The setup's screen loads them all; a fresh set loads only what is asked.
  let fresh = VoiceModelStores(
    synthesis: setup.kit.synthesis, activity: setup.kit.activity, endOfTurn: setup.kit.endOfTurn)
  fresh.loadInstalled([.endOfTurn])
  await settle(until: { fresh.store(.endOfTurn, "turns")?.isReady == true })
  #expect(fresh.store(.endOfTurn, "turns")?.isReady == true)
  #expect(fresh.store(.voice, "kokoro")?.phase == .notInstalled)
}

// MARK: - Cloud providers

@MainActor @Test func aCloudProviderIsKeptWithItsKeyInTheVaultOnlyAndListedInBothPickers() throws {
  let setup = Setup()
  let store = setup.model.cloud
  let id = try #require(store.add(form()))

  #expect(try setup.vault.key(for: id) == "sk-test-0123456789" && store.hasKey(id))
  let saved = try #require(setup.defaults.data(forKey: CloudSpeechStore.defaultsKey))
  #expect(!String(decoding: saved, as: UTF8.self).contains("sk-test"))
  #expect(store.configurations.first?.voices == ["river", "stone"])
  #expect(setup.model.hearingChoices.map(\.id) == ["apple", id])
  #expect(setup.model.voiceChoices.map(\.id) == ["apple", id])
  #expect(
    setup.model.hearingChoices.last?.disclosure
      == "Sends your voice, your vocabulary to speech.example.com.")

  setup.model.chooseVoiceProvider(id)
  #expect(setup.model.voiceId == "river")
  // Another run of the app finds the provider and its key again.
  let reopened = CloudSpeechStore(defaults: setup.defaults, vault: setup.vault)
  #expect(reopened.configurations.map(\.id) == [id] && reopened.hasKey(id))

  store.remove(id)
  #expect(try setup.vault.key(for: id) == nil && store.configurations.isEmpty)
  #expect(setup.model.hearingChoices.map(\.id) == ["apple"])
}

@MainActor @Test func aProviderThatCannotBeUsedIsNotKeptAndTheFormSaysWhy() {
  let store = Setup().model.cloud
  var bad = form()
  bad.name = " "
  #expect(store.add(bad) == nil && store.failure == "Give the provider a name.")
  #expect(store.add(form(address: "http://speech.example.com/v1")) == nil)
  #expect(store.failure?.contains("https") == true)
  #expect(store.add(form(address: "nonsense")) == nil)
  #expect(store.add(form(key: "")) == nil && store.failure == "Paste the provider's API key.")
  #expect(store.add(form(key: "two words")) == nil)
  var silent = form()
  silent.hearingModel = ""
  silent.speechModel = ""
  #expect(store.add(silent) == nil && store.configurations.isEmpty)
}

@MainActor @Test func aServerOnThisComputerNeedsNoKeyAndPlainHTTPIsAllowedThere() throws {
  let store = Setup().model.cloud
  var local = form(address: "http://127.0.0.1:8880/v1")
  local.requiresKey = false
  local.key = ""
  let id = try #require(store.add(local))
  #expect(!store.hasKey(id) && store.failure == nil)
}

@MainActor @Test func theTestAsksTheProviderForOneAnswerOfEachKindAndNeverQuotesItsText()
  async throws
{
  let transport = FakeSpeechTransport { request in
    let path = request.url?.path ?? ""
    if path.hasSuffix("/audio/transcriptions") { return (200, Data(#"{"text":""}"#.utf8)) }
    return (401, Data("sk-test-0123456789 is wrong".utf8))
  }
  let setup = Setup(transport: transport)
  let id = try #require(setup.model.cloud.add(form()))

  await setup.model.cloud.check(id)

  let lines = try #require(
    { () -> [CloudSpeechCheckLine]? in
      if case .finished(let lines) = setup.model.cloud.checks[id] { lines } else { nil }
    }())
  #expect(lines.map(\.what) == ["Hearing", "Voice"])
  #expect(lines[0].problem == nil)
  #expect(lines[1].problem == "The provider did not accept the key.")
  #expect(
    transport.requests.allSatisfy {
      $0.value(forHTTPHeaderField: "Authorization") == "Bearer sk-test-0123456789"
    })
}

@MainActor @Test func cloudEnginesNeverJoinTheComposersDictationEngines() throws {
  let setup = Setup()
  let id = try #require(setup.model.cloud.add(form()))

  #expect(setup.kit.hearingEngines.map(\.id) == ["apple", id])
  #expect(setup.kit.recognizers.registry.engines.map(\.id) == ["apple"])
  #expect(setup.kit.recognizers.choices.map(\.id) == ["apple"])
}

@MainActor @Test func aSecretInTheAddressIsRefusedAndAQueryIsKeptWithAWarning() throws {
  let store = Setup().model.cloud
  #expect(store.add(form(address: "https://user:pw@speech.example.com/v1")) == nil)
  #expect(store.failure == CloudSpeechConfiguration.userInfoProblem)
  #expect(store.add(form(address: "https://tok@speech.example.com/v1")) == nil)
  let id = try #require(store.add(form(address: "https://speech.example.com/v1?api-version=3")))
  #expect(store.configurations.first { $0.id == id }?.baseURL.query == "api-version=3")
  #expect(AvatarSettingsText.addressStored.contains("kept on this device as typed"))
}

@MainActor @Test func listingTheProvidersNeverReadsAKey() throws {
  let setup = Setup()
  let id = try #require(setup.model.cloud.add(form()))
  let reads = setup.vault.reads

  _ = setup.model.hearingRows
  _ = setup.model.voiceChoices
  let reopened = CloudSpeechStore(defaults: setup.defaults, vault: setup.vault)
  _ = reopened.engines.map { $0.unavailableReason(on: .mac) }

  #expect(setup.vault.reads == reads && reopened.hasKey(id))
}

private func savedList(_ defaults: UserDefaults) throws -> [Any] {
  let data = try #require(defaults.data(forKey: CloudSpeechStore.defaultsKey))
  let list = try JSONSerialization.jsonObject(with: data)
  return try #require(list as? [Any])
}

@MainActor @Test func anUnreadableSavedListIsNeverCutShortByTheNextChange() throws {
  let setup = Setup()
  let first = try #require(setup.model.cloud.add(form()))
  let list = try savedList(setup.defaults) + [["id": "cloud.future", "somethingNew": 1]]
  setup.defaults.set(
    try JSONSerialization.data(withJSONObject: list), forKey: CloudSpeechStore.defaultsKey)

  let reopened = CloudSpeechStore(defaults: setup.defaults, vault: setup.vault)
  #expect(reopened.configurations.map(\.id) == [first] && reopened.failure != nil)
  #expect(reopened.add(form()) != nil)

  let saved = try savedList(setup.defaults).compactMap { $0 as? [String: Any] }
  #expect(saved.count == 3 && saved.contains { $0["id"] as? String == "cloud.future" })

  // A saved value that is not a list at all is left alone.
  setup.defaults.set(Data("{}".utf8), forKey: CloudSpeechStore.defaultsKey)
  let locked = CloudSpeechStore(defaults: setup.defaults, vault: setup.vault)
  #expect(locked.add(form()) == nil && locked.configurations.isEmpty)
  #expect(setup.defaults.data(forKey: CloudSpeechStore.defaultsKey) == Data("{}".utf8))
}

@MainActor @Test func speechUsesInstalledPreparingVoiceButNotMissingOrDownloading() async {
  let loading = FakeModel(installed: true, hold: true)
  let missing = FakeModel()
  let fetching = FakeModel(hold: true)
  var kit = AvatarVoiceKit(cloud: CloudSpeechStore(defaults: scratchDefaults("speech-prep")))
  kit.synthesis = SpeechSynthesisRegistry(
    fallback: voice("apple"),
    others: [
      voice("loading", model: loading), voice("missing", model: missing),
      voice("fetching", model: fetching),
    ])

  let (_, loadingOptions) = kit.speech(
    binding: nil, voice: AvatarVoice(providerId: "loading", voiceId: "loading-1"))
  #expect(loadingOptions.voice == "loading-1")

  let (_, missingOptions) = kit.speech(
    binding: nil, voice: AvatarVoice(providerId: "missing", voiceId: "missing-1"))
  #expect(missingOptions.voice == nil)

  let fetchStore = kit.models.store(.voice, "fetching")
  fetchStore?.install()
  await settle(until: { fetchStore?.phase == .downloading(0.4) })
  let (_, fetchingOptions) = kit.speech(
    binding: nil, voice: AvatarVoice(providerId: "fetching", voiceId: "fetching-1"))
  #expect(fetchingOptions.voice == nil)

  kit.models.store(.voice, "loading")?.cancel()
  fetchStore?.cancel()
}

@MainActor @Test func avatarLoopResolvesStoredLanguageForUsedEngineNotPreferencesSelection() {
  let en: [DictationLanguage] = [.system, DictationLanguage(tag: "en-US")]
  let multiLangs = en + [DictationLanguage(tag: "pt-BR")]
  func makeEngine(_ id: String, languages: [DictationLanguage], model: FakeModel? = nil)
    -> DictationEngine
  {
    DictationEngine(
      id: id, name: id, badge: id, summary: id, platforms: Set(DictationPlatform.allCases),
      languages: languages, model: model?.info, make: { LoopFakeRecognizer() })
  }

  // Preferences selects multi (pt-BR), but active engine is english: pt-BR must not reach english.
  let defaults1 = scratchDefaults("avatar-lang-1")
  let store1 = DictationEngineStore(
    registry: DictationEngineRegistry(
      fallback: makeEngine("english", languages: en),
      others: [makeEngine("multi", languages: multiLangs, model: FakeModel(installed: true))]),
    defaults: defaults1, platform: .mac)
  store1.select("multi")
  store1.selectLanguage(DictationLanguage(tag: "pt-BR"))
  var kit1 = AvatarVoiceKit(cloud: CloudSpeechStore(defaults: defaults1))
  kit1.recognizers = store1
  let loop1 = kit1.makeLoop(binding: nil, voice: nil)
  #expect(loop1.options.language != "pt-BR")
  kit1.configure(loop1, binding: nil, voice: nil)
  #expect(loop1.options.language != "pt-BR")

  // Preferences selects english, but active engine is multi: stored pt-BR still applies to multi.
  let defaults2 = scratchDefaults("avatar-lang-2")
  let store2 = DictationEngineStore(
    registry: DictationEngineRegistry(
      fallback: makeEngine("multi", languages: multiLangs),
      others: [makeEngine("english", languages: en, model: FakeModel(installed: true))]),
    defaults: defaults2, platform: .mac)
  store2.select("english")
  store2.selectLanguage(DictationLanguage(tag: "pt-BR"))
  var kit2 = AvatarVoiceKit(cloud: CloudSpeechStore(defaults: defaults2))
  kit2.recognizers = store2
  let loop2 = kit2.makeLoop(binding: nil, voice: nil)
  #expect(loop2.options.language == "pt-BR")
  kit2.configure(loop2, binding: nil, voice: nil)
  #expect(loop2.options.language == "pt-BR")
}

private final class CancelledURLErrorVoice: SpeechSynthesizing, @unchecked Sendable {
  private let lock = NSLock()
  private var state = (started: false, ended: false)
  var started: Bool { lock.withLock { state.started } }
  var ended: Bool { lock.withLock { state.ended } }

  func synthesize(_ text: String, options: SpeechSynthesisOptions) async throws
    -> SynthesizedSpeech
  {
    lock.withLock { state.started = true }
    defer { lock.withLock { state.ended = true } }
    do {
      try await Task.sleep(for: .seconds(60))
    } catch {
      throw URLError(.cancelled)
    }
    return SynthesizedSpeech(samples: [0.1], sampleRate: 8_000)
  }
}

@MainActor @Test func stoppedVoiceTestIgnoresCancelledNetworkError() async {
  let voice = CancelledURLErrorVoice()
  let test = AvatarVoiceTest(makeAudio: { FakeAudio() })
  test.toggle(speaking: "Hello.", with: voice, options: SpeechSynthesisOptions())
  await settle(until: { voice.started })
  test.stop()
  await settle(until: { voice.ended })
  for _ in 0..<10 { await Task.yield() }
  #expect(test.state == .idle)
}

@MainActor @Test func stoppingVoiceTestStillStopsPlaybackAfterProviderBecomesUnusable() async {
  let speech = FakeModel(installed: true)
  let setup = Setup(voices: [voice("kokoro", model: speech)])
  await settle(until: { setup.kit.models.store(.voice, "kokoro")?.isReady == true })
  setup.model.chooseVoiceProvider("kokoro")
  setup.model.toggleVoiceTest()
  await settle(until: { !setup.audio.played.isEmpty })

  setup.model.modelEntries[0].actions.remove()
  setup.model.toggleVoiceTest()

  #expect(setup.model.voiceTest.state == .idle)
  #expect(setup.audio.stoppedPlayback >= 1 && !setup.audio.started)
}
