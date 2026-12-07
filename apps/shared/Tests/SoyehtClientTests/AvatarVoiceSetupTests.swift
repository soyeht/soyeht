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
  private var state = (installed: false, runs: 0)
  let hold: Bool

  init(installed: Bool = false, hold: Bool = false) {
    state.installed = installed
    self.hold = hold
  }

  var runs: Int { lock.withLock { state.runs } }
  var installed: Bool { lock.withLock { state.installed } }

  var info: DictationModelInfo {
    DictationModelInfo(
      sizeDescription: "about 5 MB", licenseName: "MIT", commercialUse: true,
      install: { report in
        let held = self.lock.withLock { () -> Bool in
          self.state.runs += 1
          return self.hold && !self.state.installed
        }
        if held {
          report(.downloading(0.4))
          try await Task.sleep(for: .seconds(60))
        }
        self.lock.withLock { self.state.installed = true }
      },
      isInstalled: { self.lock.withLock { self.state.installed } },
      remove: { self.lock.withLock { self.state.installed = false } })
  }
}

private struct Hush: SpeechSynthesizing {
  func synthesize(_ text: String, options: SpeechSynthesisOptions) async throws
    -> SynthesizedSpeech
  { SynthesizedSpeech(samples: [0.1, 0.2], sampleRate: 8_000) }
}

private func voice(_ id: String, model: FakeModel? = nil) -> SpeechSynthesisProvider {
  SpeechSynthesisProvider(
    id: id, name: "Voice \(id)", summary: "Speaks \(id)", platforms: Set(DictationPlatform.allCases),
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
    make: { SilentRecognizer() })
}

@MainActor private final class SilentRecognizer: SpeechRecognizing {
  func authorize() async -> DictationAuthorization { .authorized }
  func start(_ options: SpeechSessionOptions, onEvent: @escaping @MainActor (SpeechEvent) -> Void)
    throws {}
  func finish() {}
  func cancel() {}
}

@MainActor private func settle(until condition: () -> Bool) async {
  for _ in 0..<400 where !condition() { await Task.yield() }
}

@MainActor private struct Setup {
  let model: AvatarSettingsModel
  let kit: AvatarVoiceKit
  let vault: MemoryProviderKeyVault
  let defaults: UserDefaults

  init(
    voices: [SpeechSynthesisProvider] = [], listeners: [DictationEngine] = [],
    turns: [EndOfTurnProvider] = [], transport: any SpeechHTTPTransport = FakeSpeechTransport {
      _ in (200, Data())
    }
  ) {
    let suite = "voice-setup-\(UUID().uuidString)"
    defaults = UserDefaults(suiteName: suite) ?? .standard
    vault = MemoryProviderKeyVault()
    var kit = AvatarVoiceKit()
    kit.synthesis = SpeechSynthesisRegistry(fallback: voice("apple"), others: voices)
    kit.endOfTurn = EndOfTurnRegistry(fallback: .silence, others: turns)
    kit.recognizers = DictationEngineStore(
      registry: DictationEngineRegistry(fallback: .apple, others: listeners), defaults: defaults,
      platform: .mac)
    kit.cloud = CloudSpeechStore(defaults: defaults, vault: vault, transport: transport)
    self.kit = kit
    let client = EngineClient(socket: "/tmp/voice-setup.sock")
    client.connected = true
    model = AvatarSettingsModel(
      client: client, workspaceId: "w", kit: kit, makeAudio: { FakeAudio() },
      cache: AvatarPictureCache(root: FileManager.default.temporaryDirectory.appending(
        path: "voice-setup-\(UUID().uuidString)")))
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

@MainActor @Test func aModelThatFailsToLoadIsNotOfferedAndSaysSoInTheRow() async {
  let broken = FakeModel(installed: true)
  let store = DictationModelStore(
    DictationModelInfo(
      sizeDescription: "about 5 MB", licenseName: "MIT",
      install: { _ in throw CloudSpeechError.badResponse },
      isInstalled: { broken.installed }, remove: {}))
  store.loadIfInstalled()
  await settle(until: { if case .failed = store.phase { true } else { false } })
  #expect(store.phase == .failed(CloudSpeechError.badResponse.localizedDescription))
  #expect(!store.isReady && store.isInstalled)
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

@MainActor @Test func theTestAsksTheProviderForOneAnswerOfEachKindAndNeverQuotesItsText() async throws
{
  let transport = FakeSpeechTransport { request in
    let path = request.url?.path ?? ""
    if path.hasSuffix("/audio/transcriptions") { return (200, Data(#"{"text":""}"#.utf8)) }
    return (401, Data("sk-test-0123456789 is wrong".utf8))
  }
  let setup = Setup(transport: transport)
  let id = try #require(setup.model.cloud.add(form()))

  await setup.model.cloud.check(id)

  let lines = try #require({ () -> [CloudSpeechCheckLine]? in
    if case .finished(let lines) = setup.model.cloud.checks[id] { lines } else { nil }
  }())
  #expect(lines.map(\.what) == ["Hearing", "Voice"])
  #expect(lines[0].problem == nil)
  #expect(lines[1].problem == "The provider did not accept the key.")
  #expect(transport.requests.allSatisfy { $0.value(forHTTPHeaderField: "Authorization") == "Bearer sk-test-0123456789" })
}
