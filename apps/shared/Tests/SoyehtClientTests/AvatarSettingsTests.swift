import Foundation
import SoyehtProtocol
import SoyehtVoice
import Testing

@testable import SoyehtClient

// MARK: - Fixtures

private struct Echo: SpeechSynthesizing {
  let id: String
  init(_ id: String = "echo") { self.id = id }
  func synthesize(_ text: String, options: SpeechSynthesisOptions) async throws
    -> SynthesizedSpeech
  {
    SynthesizedSpeech(samples: [0.1, 0.2], sampleRate: 8_000)
  }
}

private func provider(
  _ id: String, installed: Bool? = nil, cloud: CloudProviderInfo? = nil,
  commercialUse: Bool = true, availability: DictationAvailability = .available,
  voices: [SpeechVoice]? = nil
) -> SpeechSynthesisProvider {
  let list =
    voices ?? [
      SpeechVoice(id: "\(id)-1", name: "One", language: "en-US"),
      SpeechVoice(id: "\(id)-2", name: "Two", language: "pt-BR"),
    ]
  return SpeechSynthesisProvider(
    id: id, name: "Voice \(id)", summary: "Speaks as \(id)",
    platforms: Set(DictationPlatform.allCases),
    license: ProviderLicense(name: "Terms of \(id)", commercialUse: commercialUse),
    voices: { list },
    model: installed.map { flag in
      DictationModelInfo(
        sizeDescription: "about 9 MB", licenseName: "Terms of \(id)", install: { _ in },
        isInstalled: { flag }, remove: {})
    },
    cloud: cloud, availability: { availability }, make: { Echo(id) })
}

private func harness(_ id: String, available: Bool = true) -> HarnessInfo {
  HarnessInfo(
    id: id, name: id.capitalized, available: available, capabilities: [], options: [],
    authMethods: [], setupState: available ? .ready : .not_installed)
}

private func avatar(_ id: String, _ name: String, voice: AvatarVoice? = nil) -> Avatar {
  Avatar(
    avatarId: id, name: name, kind: "uploaded", sourceHash: String(repeating: "a", count: 64),
    voice: voice, createdAt: "2026-12-01T10:00:00Z")
}

private func binding(
  _ workspace: String = "w", avatar id: String = "a1", revision: String = "1",
  harness: String = "claude", persona: String = "Be brief."
) -> AvatarBinding {
  AvatarBinding(
    workspaceId: workspace, avatarId: id, harness: harness,
    hearing: AvatarHearing(providerId: "apple", language: "pt-BR"),
    voice: AvatarVoice(providerId: "local", voiceId: "local-2"), persona: persona,
    revision: revision)
}

/// What the engine was asked, in order.
@MainActor private final class Calls {
  var methods: [RequestMethod] = []
  var params: [RequestMethod: JsonValue] = [:]
  var refuseAssign: ClientFailure?
  var refuseList: ClientFailure?
  var refuseRename: ClientFailure?
  var refuseCreate: ClientFailure?
  var holdCreate: (() async -> Void)?
  var holdAssign: (() async -> Void)?
  var listed: AvatarListResult?
}

@MainActor private final class Gate {
  private var entered = false
  private var onEnter: CheckedContinuation<Void, Never>?
  private var release: CheckedContinuation<Void, Never>?

  func hold() async {
    entered = true
    onEnter?.resume()
    onEnter = nil
    await withCheckedContinuation { release = $0 }
  }

  func waitUntilHeld() async {
    if !entered { await withCheckedContinuation { onEnter = $0 } }
  }

  func open() { release?.resume() }
}

@MainActor private struct Bench {
  let client = EngineClient(socket: "/tmp/avatar-settings.sock")
  let calls = Calls()
  let audio = FakeAudio()
  let model: AvatarSettingsModel
  let directory = FileManager.default.temporaryDirectory.appending(
    path: "bench-\(UUID().uuidString)")

  init(
    bound: AvatarBinding? = nil, avatars: [Avatar] = [avatar("a1", "Maya"), avatar("a2", "Noor")],
    harnesses: [HarnessInfo]? = nil,
    voices: SpeechSynthesisRegistry = SpeechSynthesisRegistry(
      fallback: provider("local"),
      others: [
        provider("later", installed: false),
        provider(
          "cloud",
          cloud: CloudProviderInfo(
            host: "speech.example.com", sends: [.text], sentUnencrypted: true),
          commercialUse: false),
      ])
  ) {
    client.connected = true
    client.harnesses =
      harnesses ?? [harness("claude"), harness("codex"), harness("gone", available: false)]
    client.agentCatalogues["claude"] = AgentCatalogue()
    client.agentCatalogues["codex"] = AgentCatalogue()
    client.avatars.load(
      AvatarListResult(avatars: avatars, bindings: bound.map { [$0] } ?? []))
    var kit = AvatarVoiceKit()
    kit.synthesis = voices
    kit.recognizers = DictationEngineStore(
      registry: .appleOnly, defaults: scratchDefaults("bench"))
    let (calls, audio, client) = (calls, audio, client)
    client.requestStub = { method, params in
      calls.methods.append(method)
      calls.params[method] = params
      switch method {
      case .avatarList:
        if let refusal = calls.refuseList { throw refusal }
        if let listed = calls.listed { return try .encoded(listed) }
        return try .encoded(
          AvatarListResult(
            avatars: client.avatars.avatars,
            bindings: Array(client.avatars.bindings.values)))
      case .avatarCreate:
        if let hold = calls.holdCreate { await hold() }
        if let refusal = calls.refuseCreate { throw refusal }
        return try .encoded(
          AvatarCreateResult(avatar: avatar("new", params["name"].string ?? "")))
      case .avatarRename:
        if let refusal = calls.refuseRename { throw refusal }
        return try .encoded(
          AvatarRenameResult(
            avatar: avatar(params["avatarId"].string ?? "", params["name"].string ?? "")))
      case .avatarAssign:
        if let hold = calls.holdAssign { await hold() }
        if let refusal = calls.refuseAssign { throw refusal }
        let held = Int(params["baseRevision"].string ?? "0") ?? 0
        return try .encoded(
          AvatarAssignResult(
            binding: AvatarBinding(
              workspaceId: params["workspaceId"].string ?? "",
              avatarId: params["avatarId"].string ?? "", harness: params["harness"].string ?? "",
              model: params["model"].string, effort: params["effort"].string,
              hearing: params["hearing"]["providerId"].string.map {
                AvatarHearing(providerId: $0, language: params["hearing"]["language"].string)
              },
              voice: params["voice"]["providerId"].string.map {
                AvatarVoice(
                  providerId: $0, voiceId: params["voice"]["voiceId"].string ?? "")
              },
              persona: params["persona"].string ?? "", revision: String(held + 1))))
      default:
        throw ClientFailure.invalidFrame
      }
    }
    model = AvatarSettingsModel(
      client: client, workspaceId: "w", kit: kit, makeAudio: { audio },
      cache: AvatarPictureCache(root: directory), languages: ["en-US"])
  }
}

// MARK: - The draft

@Test func theDraftBecomesTheCallAndWhatWasNotChosenIsLeftOut() {
  var draft = AvatarSettingsDraft()
  draft.avatarId = "a1"
  draft.harness = "claude"
  draft.persona = "Be brief."
  let bare = draft.assignment(workspaceId: "w", languageTag: nil)
  #expect(bare.model == nil && bare.effort == nil && bare.hearing == nil && bare.voice == nil)
  draft.model = "opus"
  draft.hearingProvider = "apple"
  draft.voiceProvider = "local"
  draft.voiceId = "local-1"
  let full = draft.assignment(workspaceId: "w", languageTag: "pt-BR")
  #expect(full.model == "opus")
  #expect(full.hearing?.providerId == "apple" && full.hearing?.language == "pt-BR")
  #expect(full.voice?.providerId == "local" && full.voice?.voiceId == "local-1")
  draft.voiceId = ""
  #expect(draft.assignment(workspaceId: "w", languageTag: nil).voice == nil)
}

@Test func anotherHarnessDropsTheModelAndEffortOfTheLastOne() {
  var draft = AvatarSettingsDraft()
  draft.harness = "claude"
  draft.model = "opus"
  draft.effort = "high"
  draft.chooseHarness("claude")
  #expect(draft.model == "opus")
  draft.chooseHarness("codex")
  #expect(draft.model.isEmpty && draft.effort.isEmpty)
}

// MARK: - The screen

@MainActor @Test func aWorkspaceWithNoAvatarStartsFromTheDefaultsAndNeedsOnlyAnAvatar() {
  let bench = Bench()
  let model = bench.model
  #expect(!model.hasBinding)
  #expect(model.harnessId == "claude" || model.harnessId == "codex")
  #expect(model.hearingId == "apple")
  #expect(model.voiceProviderId == "local" && model.voiceId == "local-1")
  #expect(model.personaIsSuggestion)
  #expect(model.blocker == .noAvatar && !model.canSave)

  model.select(model.avatars[0])
  #expect(model.name == "Maya")
  #expect(model.blocker == nil && model.canSave)
}

@MainActor @Test func savingGivesTheWorkspaceTheAvatarWithAZeroRevisionAndRecordsTheAnswer() async {
  let bench = Bench()
  let model = bench.model
  model.select(model.avatars[1])
  model.chooseHarness("codex")
  model.persona = "Speak Portuguese."

  let saved = await model.save()

  #expect(saved)
  #expect(bench.calls.methods == [.avatarAssign])
  let sent = bench.calls.params[.avatarAssign]
  #expect(sent?["avatarId"].string == "a2" && sent?["harness"].string == "codex")
  #expect(sent?["baseRevision"].string == "0")
  #expect(sent?["persona"].string == "Speak Portuguese.")
  #expect(sent?["voice"]["voiceId"].string == "local-1")
  #expect(bench.client.avatars.binding(for: "w")?.revision == "1")
  #expect(model.hasBinding && !model.hasChanges && !model.canSave)
}

@MainActor @Test func aRenamedAvatarIsAssignedBeforeItIsRenamedAndTheNextSaveNamesTheNewRevision()
  async
{
  let bench = Bench(bound: binding())
  let model = bench.model
  #expect(model.persona == "Be brief." && model.hearingLanguage.id == "pt-BR")
  #expect(!model.hasChanges)

  model.name = "  Maya Rose "
  model.persona = "Be brief and warm."
  #expect(await model.save())

  #expect(bench.calls.methods == [.avatarAssign, .avatarRename])
  #expect(bench.calls.params[.avatarRename]?["name"].string == "Maya Rose")
  #expect(bench.calls.params[.avatarAssign]?["baseRevision"].string == "1")
  #expect(bench.client.avatars.avatar("a1")?.name == "Maya Rose")

  model.persona = "Be warm."
  #expect(await model.save())
  #expect(bench.calls.params[.avatarAssign]?["baseRevision"].string == "2")
}

@MainActor @Test func aRefusedSaveRenamesNothingAndAFailedRenameKeepsTheTypedName() async {
  let bench = Bench(bound: binding())
  let model = bench.model
  model.name = "Maya Rose"
  model.persona = "Be warm."
  bench.calls.refuseAssign = .remote(ErrorKind.pane_busy.rawValue, "Busy")

  #expect(!(await model.save()))
  #expect(bench.calls.methods == [.avatarAssign])
  #expect(bench.client.avatars.avatar("a1")?.name == "Maya")

  bench.calls.refuseAssign = nil
  bench.calls.refuseRename = .remote(ErrorKind.internal_error.rawValue, "Rename failed")
  #expect(!(await model.save()))
  #expect(bench.calls.methods == [.avatarAssign, .avatarAssign, .avatarRename])
  #expect(model.name == "Maya Rose" && model.persona == "Be warm." && model.hasChanges)
  #expect(model.failure?.contains("settings were saved") == true)

  bench.calls.refuseRename = nil
  #expect(await model.save())
  #expect(bench.client.avatars.avatar("a1")?.name == "Maya Rose")
}

@MainActor @Test func aNameTypedBackToTheOldOneIsNotAChange() {
  let bench = Bench(bound: binding())
  bench.model.name = "Maya!"
  #expect(bench.model.hasChanges)
  bench.model.name = "Maya"
  #expect(!bench.model.hasChanges)
}

@MainActor @Test func aSaveAnotherDeviceOutdatedKeepsEditsTakesNewSettingsAndSavesAtOnce() async {
  let bench = Bench(bound: binding())
  let model = bench.model
  model.persona = "Mine."
  bench.calls.refuseAssign = .remote(ErrorKind.stale_version.rawValue, "stale")
  // The other device changed the harness and persona, and `avatar.changed` has not landed yet.
  bench.calls.listed = AvatarListResult(
    avatars: bench.client.avatars.avatars,
    bindings: [binding(revision: "2", harness: "codex", persona: "Theirs.")])

  #expect(!(await model.save()))

  #expect(bench.calls.methods == [.avatarAssign, .avatarList])
  #expect(model.harnessId == "codex", "untouched field comes from the engine")
  #expect(model.persona == "Mine.", "touched field is kept")
  #expect(model.hasChanges && model.canSave)
  #expect(model.failure == AvatarSettingsText.staleVersion)

  bench.calls.refuseAssign = nil
  #expect(await model.save())
  #expect(bench.calls.params[.avatarAssign]?["baseRevision"].string == "2")
  #expect(bench.calls.params[.avatarAssign]?["harness"].string == "codex")
  #expect(bench.calls.params[.avatarAssign]?["persona"].string == "Mine.")
}

@MainActor @Test func anotherFailureKeepsTheDraftAndSaysWhy() async {
  let bench = Bench(bound: binding())
  let m = bench.model
  m.persona = "Mine."
  bench.calls.refuseAssign = .remote(ErrorKind.harness_unavailable.rawValue, "No such agent")
  #expect(!(await m.save()) && m.persona == "Mine." && m.hasChanges)
  #expect(m.statusText == "No such agent")
  bench.client.connected = false
  #expect(m.statusText == PaneMenuAvailability.waitsForEngine)
  bench.client.connected = true
  m.name = "   "
  #expect(m.failure == nil && m.statusText == AvatarSettingsBlocker.nameBlank.explanation)
}

@MainActor @Test func theLimitsAndTheAgentStopTheSaveWithAReasonForEach() {
  let bench = Bench(bound: binding())
  let model = bench.model
  model.name = "   "
  #expect(model.blocker == .nameBlank)
  model.name = String(repeating: "n", count: ProtocolLimits.avatarNameChars + 1)
  #expect(model.blocker == .nameTooLong)
  model.name = "Maya"
  model.persona = String(repeating: "p", count: ProtocolLimits.avatarPersonaChars + 1)
  #expect(model.blocker == .personaTooLong)
  model.persona = "ok"
  model.chooseHarness("gone")
  #expect(model.blocker == .agentNotReady)
  #expect(!model.harnesses.map(\.id).contains("gone"))
  bench.client.connected = false
  #expect(model.statusText == "Reconnecting to the engine…" && !model.canSave)
  for blocker in [AvatarSettingsBlocker.noAvatar, .noAgent, .hearingNotReady, .voiceNotReady] {
    #expect(!blocker.explanation.isEmpty)
  }
}

@MainActor @Test func aProviderThatIsNotReadyCannotBeChosenAndTheRowSaysWhatItNeeds() {
  let bench = Bench()
  let model = bench.model
  let rows = Dictionary(uniqueKeysWithValues: model.voiceRows.map { ($0.id, $0) })
  #expect(rows["local"]?.isUsable == true)
  #expect(rows["later"]?.needsModel == true && rows["later"]?.isUsable == false)
  #expect(
    rows["cloud"]?.disclosure
      == "Sends the words it speaks or hears to speech.example.com. It is sent over plain HTTP: others can read it."
  )
  #expect(rows["cloud"]?.licenseLabel == "Research use only (Terms of cloud)")
  #expect(rows["local"]?.licenseLabel == nil)

  model.chooseVoiceProvider("later")
  #expect(model.voiceProviderId == "local")
  model.chooseVoiceProvider("cloud")
  #expect(model.voiceProviderId == "cloud" && model.voiceId == "cloud-1")
}

@MainActor @Test func anAvatarThatHasAVoiceBringsItToAWorkspaceThatChoseNone() {
  let voiced = avatar("v", "Vee", voice: AvatarVoice(providerId: "cloud", voiceId: "cloud-2"))
  let bench = Bench(avatars: [voiced])
  bench.model.select(voiced)
  #expect(bench.model.voiceProviderId == "cloud" && bench.model.voiceId == "cloud-2")
}

// MARK: - A picture, and the voice test

@MainActor @Test func aChosenPictureIsNamedFromItsFileAddedAndChosenForTheWorkspace() async throws {
  let bench = Bench()
  let model = bench.model
  await model.intake.choose(data: encodedImage(width: 90, height: 60), suggestedName: "Portrait")
  #expect(model.intake.name == "Portrait" && model.intake.face != nil && model.intake.canAdd)

  model.intake.name = "  "
  #expect(!model.intake.canAdd && model.intake.blocker == "Give the avatar a name.")
  model.intake.name = "Ana"
  await model.addPicture()

  let sent = try #require(bench.calls.params[.avatarCreate])
  #expect(sent["name"].string == "Ana" && sent["kind"].string == "uploaded")
  #expect(sent["picture"]["mimeType"].string == "image/png")
  #expect(model.selectedAvatarId == "new" && model.name == "Ana")
  #expect(model.avatars.map(\.avatarId) == ["a1", "a2", "new"])
  #expect(model.intake.picture == nil)
  #expect(model.face(of: model.avatars[2]) != nil)
}

@MainActor @Test func aFileThatIsNotAPictureSaysSoAndAddsNothing() async {
  let bench = Bench()
  await bench.model.intake.choose(data: Data("nope".utf8), suggestedName: "x")
  #expect(bench.model.intake.failure == AvatarPictureFailure.unreadable.message)
  #expect(bench.model.intake.picture == nil && bench.calls.methods.isEmpty)
}

@MainActor @Test func fileImportAndEmptyPhotoFailuresAreRecorded() async {
  let bench = Bench()
  let intake = bench.model.intake
  await intake.choose(.failure(CocoaError(.fileReadUnknown)))
  #expect(intake.failure == "That file could not be read." && intake.picture == nil)

  await intake.choose(photo: nil)
  #expect(intake.failure == "That photo could not be read." && intake.picture == nil)

  await intake.choose(photo: encodedImage(width: 40, height: 40))
  #expect(intake.failure == nil && intake.picture?.width == 40)
}

@MainActor @Test func theTestButtonSpeaksASampleWithTheChosenVoiceAndStopsOnTheSecondPress() async {
  let bench = Bench(bound: binding())
  let model = bench.model
  model.toggleVoiceTest()
  #expect(model.voiceTest.isSpeaking)
  await settle { !bench.audio.played.isEmpty }
  #expect(bench.audio.played.count == 1 && bench.audio.playbackOnlyCount == 1)

  model.toggleVoiceTest()
  #expect(model.voiceTest.state == .idle)
  #expect(bench.audio.stoppedPlayback >= 1 && !bench.audio.started)
}

@MainActor @Test func aSavedVoiceThatIsNoLongerReadyStopsTheSaveAndTheTest() {
  var saved = binding()
  saved.voice = AvatarVoice(providerId: "later", voiceId: "later-1")
  let bench = Bench(bound: saved)
  #expect(bench.model.blocker == .voiceNotReady)
  bench.model.toggleVoiceTest()
  #expect(bench.model.voiceTest.state == .failed("Choose a voice that is ready first."))
  #expect(bench.audio.played.isEmpty)
  #expect(AvatarSettingsText.sample(name: "Maya") == "Hello, I am Maya. This is how I sound.")
  #expect(AvatarSettingsText.sample(name: "") == "Hello. This is how I sound.")
}

@MainActor @Test func anOlderBindingNeverReplacesANewerOne() {
  let bench = Bench(bound: binding(revision: "9"))
  bench.client.avatars.record(binding(revision: "10", persona: "newer"))
  bench.client.avatars.record(binding(revision: "9", persona: "older"))
  #expect(bench.client.avatars.binding(for: "w")?.persona == "newer")
}

@MainActor @Test func aProviderSetUpOnAnotherDeviceIsShownAsSuchBlocksNothingAndIsKept() async {
  var elsewhere = binding()
  elsewhere.voice = AvatarVoice(providerId: "cloud.mine-1a2b3c", voiceId: "river")
  elsewhere.hearing = AvatarHearing(providerId: "cloud.mine-1a2b3c", language: "pt-BR")
  let bench = Bench(bound: elsewhere)
  let model = bench.model

  #expect(model.blocker == nil)
  #expect(model.voiceChoices.last?.name == "Set up on another device")
  #expect(model.hearingChoices.last?.id == "cloud.mine-1a2b3c")
  model.persona = "Another persona."
  #expect(await model.save())
  let sent = bench.calls.params[.avatarAssign]
  #expect(sent?["voice"]["providerId"].string == "cloud.mine-1a2b3c")
  #expect(sent?["voice"]["voiceId"].string == "river")
  #expect(sent?["hearing"]["providerId"].string == "cloud.mine-1a2b3c")
  #expect(sent?["hearing"]["language"].string == "pt-BR")

  model.chooseVoiceProvider("local")
  #expect(model.voiceProviderId == "local")
  #expect(!model.voiceChoices.contains { $0.name == "Set up on another device" })
}

@MainActor @Test func retryingAddToLibraryReusesItsKeyAndAChangeMintsANewOne() async throws {
  let bench = Bench()
  let intake = bench.model.intake
  await intake.choose(data: encodedImage(width: 40, height: 40), suggestedName: "Ana")
  bench.calls.refuseCreate = .disconnected

  #expect(await intake.add() == nil)
  let first = try #require(bench.calls.params[.avatarCreate]?["idempotencyKey"].string)

  #expect(await intake.add() == nil)
  let retry = try #require(bench.calls.params[.avatarCreate]?["idempotencyKey"].string)
  #expect(retry == first)

  intake.name = "Ana 2"
  #expect(await intake.add() == nil)
  let renamed = try #require(bench.calls.params[.avatarCreate]?["idempotencyKey"].string)
  #expect(renamed != first)

  await intake.choose(data: encodedImage(width: 30, height: 30), suggestedName: "Ana 2")
  bench.calls.refuseCreate = nil
  #expect(await intake.add() != nil)
  let newPicture = try #require(bench.calls.params[.avatarCreate]?["idempotencyKey"].string)
  #expect(newPicture != renamed)
}

@MainActor @Test func speechFallsBackWithoutAForeignVoiceWhenTheProviderCannotBeUsed() {
  var kit = AvatarVoiceKit()
  kit.synthesis = SpeechSynthesisRegistry(
    fallback: provider("local"),
    others: [
      provider("uninstalled", installed: false),
      provider("offline", availability: .unavailable("No key")),
    ])
  let bound = binding()
  for (providerId, voiceId) in [
    ("uninstalled", "uninstalled-1"), ("offline", "offline-1"), ("unknown", "foreign-voice"),
  ] {
    let (synth, options) = kit.speech(
      binding: bound, voice: AvatarVoice(providerId: providerId, voiceId: voiceId))
    #expect((synth as? Echo)?.id == "local", "\(providerId)")
    #expect(options.voice == nil, "\(providerId)")
    #expect(options.language == "pt-BR", "\(providerId)")
  }
  let (usable, usableOptions) = kit.speech(
    binding: bound, voice: AvatarVoice(providerId: "local", voiceId: "local-2"))
  #expect((usable as? Echo)?.id == "local")
  #expect(usableOptions.voice == "local-2")
}

@MainActor @Test func unknownModelEffortAndVoiceAreShownByTheirOwnId() {
  var custom = binding()
  custom.model = "retired-model"
  custom.effort = "ultra"
  custom.voice = AvatarVoice(providerId: "local", voiceId: "missing-voice")
  let bench = Bench(bound: custom)
  let model = bench.model
  #expect(model.modelName == "retired-model")
  #expect(model.effortName == "ultra")
  #expect(model.voiceName == "missing-voice")
  model.modelId = ""
  model.effortId = ""
  model.voiceId = ""
  #expect(model.modelName == nil && model.effortName == nil && model.voiceName == nil)
}

@MainActor @Test func deletingAnAvatarTakesItOutOfTheLibraryAndAsksTheEngineOnce() async throws {
  let bench = Bench()
  let client = bench.client
  client.requestStub = { method, params in
    #expect(method == .avatarDelete)
    return try .encoded(
      AvatarDeleteResult(avatarId: params["avatarId"].string ?? "", removed: true))
  }
  try await client.avatars.delete("a1", through: client)
  #expect(client.avatars.avatars.map(\.avatarId) == ["a2"])
}

@MainActor @Test func avatarNameAndPersonaLimitsCountAndCutUnicodeScalars() async {
  let bench = Bench(bound: binding())
  let pair = "e\u{0301}"
  let overName = String(repeating: pair, count: ProtocolLimits.avatarNameChars / 2 + 1)
  #expect(overName.count <= ProtocolLimits.avatarNameChars)
  bench.model.name = overName
  #expect(bench.model.blocker == .nameTooLong)

  let overPersona = String(repeating: pair, count: ProtocolLimits.avatarPersonaChars / 2 + 1)
  #expect(overPersona.count <= ProtocolLimits.avatarPersonaChars)
  bench.model.name = "Maya"
  bench.model.persona = overPersona
  #expect(bench.model.blocker == .personaTooLong)

  await bench.model.intake.choose(
    data: encodedImage(width: 40, height: 40), suggestedName: overName)
  #expect(bench.model.intake.name.unicodeScalars.count == ProtocolLimits.avatarNameChars)
  #expect(bench.model.intake.blocker == nil)
  bench.model.intake.name = overName
  #expect(bench.model.intake.blocker != nil)
}

@Test func mergingDropsDependentEditsWhenRemoteChangedTheirParent() {
  var base = AvatarSettingsDraft()
  base.harness = "claude"
  base.model = "sonnet"
  base.effort = "medium"
  base.hearingProvider = "apple"
  base.hearingLanguage = "en-US"
  base.voiceProvider = "local"
  base.voiceId = "local-1"

  let cases:
    [(
      name: String, local: (inout AvatarSettingsDraft) -> Void,
      remote: (inout AvatarSettingsDraft) -> Void
    )] = [
      (
        "harness",
        {
          $0.model = "opus"
          $0.effort = "high"
        },
        {
          $0.harness = "codex"
          $0.model = "gpt"
          $0.effort = "low"
        }
      ),
      (
        "hearing", { $0.hearingLanguage = "pt-BR" },
        {
          $0.hearingProvider = "whisper"
          $0.hearingLanguage = "fr-FR"
        }
      ),
      (
        "voice", { $0.voiceId = "local-2" },
        {
          $0.voiceProvider = "cloud"
          $0.voiceId = "cloud-1"
        }
      ),
    ]

  for entry in cases {
    var local = base
    entry.local(&local)
    var remote = base
    entry.remote(&remote)
    #expect(local.merged(base: base, remote: remote) == remote, "\(entry.name): remote parent")
    #expect(local.merged(base: base, remote: base) == local, "\(entry.name): same parent")
  }
}

@MainActor @Test func aKnownVoiceProviderWithNoVoiceBlocksSaveWhileAnUnknownOneDoesNot() {
  let emptyCloud = provider(
    "empty.cloud",
    cloud: CloudProviderInfo(host: "speech.example.com", sends: [.text], sentUnencrypted: false),
    voices: [])
  let bench = Bench(
    bound: binding(),
    voices: SpeechSynthesisRegistry(fallback: provider("local"), others: [emptyCloud]))
  let model = bench.model
  model.chooseVoiceProvider("empty.cloud")
  #expect(model.voiceProviderId == "empty.cloud" && model.voiceId.isEmpty)
  #expect(model.blocker == .voiceNotReady && !model.canSave)

  var elsewhere = binding()
  elsewhere.voice = AvatarVoice(providerId: "cloud.other", voiceId: "")
  let otherBench = Bench(bound: elsewhere)
  #expect(otherBench.model.blocker == nil)
}

@MainActor @Test func editsAreIgnoredWhileSaveIsInFlight() async {
  let bench = Bench(bound: binding(revision: "1", harness: "claude", persona: "Be brief."))
  let model = bench.model
  model.persona = "Be warm."
  let gate = Gate()
  bench.calls.holdAssign = { await gate.hold() }

  let saving = Task { await model.save() }
  await gate.waitUntilHeld()
  #expect(model.isSaving)

  model.select(model.avatars[1])
  model.name = "Changed"
  model.chooseHarness("codex")
  model.chooseVoiceProvider("cloud")
  model.persona = "Lost edit."
  #expect(model.selectedAvatarId == "a1" && model.name == "Maya")
  #expect(model.harnessId == "claude" && model.voiceProviderId == "local")
  #expect(model.persona == "Be warm.")

  gate.open()
  #expect(await saving.value)
  #expect(!model.isSaving && !model.hasChanges)
}

@MainActor @Test func aSecondPictureIsIgnoredWhileTheFirstIsBeingAdded() async {
  let bench = Bench()
  let intake = bench.model.intake
  await intake.choose(data: encodedImage(width: 40, height: 40), suggestedName: "First")
  let gate = Gate()
  bench.calls.holdCreate = { await gate.hold() }
  let adding = Task { await intake.add() }
  await gate.waitUntilHeld()
  #expect(intake.isWorking)

  await intake.choose(data: encodedImage(width: 30, height: 30), suggestedName: "Second")
  await intake.choose(.failure(CocoaError(.fileReadUnknown)))
  #expect(intake.isWorking && intake.name == "First" && intake.picture?.width == 40)
  #expect(intake.failure == nil)

  gate.open()
  let created = await adding.value
  #expect(created?.name == "First")
  #expect(!intake.isWorking && intake.picture == nil)
}

@MainActor @Test func saveSendsTheDraftsRevisionEvenWhenALiveUpdateArrivedMeanwhile() async {
  let bench = Bench(bound: binding(revision: "1", harness: "claude", persona: "Be brief."))
  let model = bench.model
  // Another device updates the binding while the sheet is open.
  bench.client.avatars.record(binding(revision: "2", harness: "codex", persona: "Theirs."))
  model.persona = "Mine."
  bench.calls.refuseAssign = .remote(ErrorKind.stale_version.rawValue, "stale")

  #expect(!(await model.save()))
  #expect(bench.calls.params[.avatarAssign]?["baseRevision"].string == "1")
  #expect(model.harnessId == "codex" && model.persona == "Mine.")

  bench.calls.refuseAssign = nil
  #expect(await model.save())
  #expect(bench.calls.params[.avatarAssign]?["baseRevision"].string == "2")

  model.persona = "Again."
  #expect(await model.save())
  #expect(bench.calls.params[.avatarAssign]?["baseRevision"].string == "3")
}

@MainActor @Test func defaultHarnessSettlesWhenHarnessesArriveWithoutOverwritingAChoice() async {
  let bench = Bench(harnesses: [])
  let model = bench.model
  #expect(model.harnessId.isEmpty && !model.hasChanges)
  model.select(model.avatars[0])
  #expect(model.blocker == .noAgent && !model.canSave)

  bench.client.harnesses = [harness("claude"), harness("codex")]
  await settle { !model.harnessId.isEmpty }
  #expect(model.harnessId == "claude" || model.harnessId == "codex")
  #expect(model.blocker == nil && model.canSave)

  let chosenBench = Bench(harnesses: [])
  chosenBench.client.preferredHarnessId = "claude"
  chosenBench.model.chooseHarness("codex")
  chosenBench.client.harnesses = [harness("claude"), harness("codex")]
  await Task.yield()
  #expect(chosenBench.model.harnessId == "codex")
}

@MainActor @Test func retryingASaveThatAlreadyCommittedCompletesWithoutAStaleError() async {
  let bench = Bench(bound: binding(revision: "1", persona: "Be brief."))
  let model = bench.model
  model.persona = "Mine."
  // First save commits on the engine, then disconnects before the reply arrives.
  bench.calls.refuseAssign = .disconnected
  #expect(!(await model.save()))

  // After reconnecting, the engine already holds revision 2 with the person's edit.
  bench.calls.refuseAssign = .remote(ErrorKind.stale_version.rawValue, "stale")
  bench.calls.listed = AvatarListResult(
    avatars: bench.client.avatars.avatars,
    bindings: [binding(revision: "2", persona: "Mine.")])

  #expect(await model.save())
  #expect(model.failure == nil)
  #expect(!model.hasChanges && !model.canSave)
}

@MainActor @Test func staleRecoveryHandlesRefreshErrorBlockerCatalogueAndSameRename() async {
  let b = Bench(bound: binding(revision: "1", harness: "claude"))
  let m = b.model
  b.client.agentCatalogues["codex"] = nil
  m.name = "Grace"
  b.calls.refuseAssign = .remote(ErrorKind.stale_version.rawValue, "stale")
  b.calls.refuseList = .disconnected
  #expect(!(await m.save()) && m.failure == ClientFailure.disconnected.localizedDescription)
  b.calls.refuseList = nil
  let next = [binding(revision: "2", harness: "codex")]
  b.calls.listed = AvatarListResult(avatars: [avatar("a1", "Grace")], bindings: next)
  #expect(await m.save() && !m.hasChanges && m.failure == nil)
  // The agent the other window chose has its models read.
  #expect(await settle(within: .seconds(600)) { b.calls.methods.contains(.modelList) })
  m.name = "Ada"
  b.client.avatars.load(AvatarListResult(avatars: [avatar("a1", "Ada")], bindings: next))
  #expect(!m.hasChanges)
  m.persona = "Mine."
  b.calls.listed = AvatarListResult(
    avatars: [avatar("a1", "Ada")], bindings: [binding(revision: "3", harness: "gone")])
  #expect(!(await m.save()) && m.blocker == .agentNotReady && m.failure == nil)
  #expect(m.statusText == AvatarSettingsBlocker.agentNotReady.explanation)
}
