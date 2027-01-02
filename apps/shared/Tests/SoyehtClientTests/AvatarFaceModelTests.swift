import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

private func imageProvider(
  _ id: String, needsKey: Bool, endpoint: String?, keyHosts: [String] = [], model: String? = nil
) -> AvatarImageProvider {
  AvatarImageProvider(
    id: id, name: "Service \(id)", summary: "Edits the picture.",
    locality: needsKey ? "cloud" : "local",
    sends: needsKey ? ["picture", "text"] : [], license: AvatarImageLicense(name: "Terms of \(id)"),
    needsKey: needsKey, keySet: !keyHosts.isEmpty, keyHosts: keyHosts, endpoint: endpoint,
    model: model, takesModel: needsKey)
}

private func avatar(build: AvatarBuild? = nil) -> Avatar {
  Avatar(
    avatarId: "a1", name: "Maya", kind: "uploaded", sourceHash: String(repeating: "a", count: 64),
    createdAt: "2026-12-01T10:00:00Z", build: build)
}

/// What the engine was asked, and what it answers, for the face section.
@MainActor private final class Engine {
  var requests: [(method: RequestMethod, params: JsonValue)] = []
  var providers = [
    imageProvider("local", needsKey: false, endpoint: "http://127.0.0.1:8188"),
    imageProvider("cloud", needsKey: true, endpoint: nil),
  ]
  var models = AvatarModelsStatus(
    models: [AvatarModel(id: "face-detector", bytes: "29000000", installed: false)],
    installing: false)
  var refuseKey: ClientFailure?

  func params(_ method: RequestMethod) -> JsonValue? {
    requests.last { $0.method == method }?.params
  }
}

@MainActor private func bench(build: AvatarBuild? = AvatarBuild(state: "none"))
  async -> (EngineClient, AvatarFaceModel, Engine)
{
  let client = EngineClient(socket: "/tmp/avatar-face.sock")
  let engine = Engine()
  client.connected = true
  client.avatars.load(AvatarListResult(avatars: [avatar(build: build)], bindings: []))
  client.requestStub = { method, params in
    engine.requests.append((method, params))
    switch method {
    case .avatarProviders: return try .encoded(AvatarProvidersResult(providers: engine.providers))
    case .avatarModelsStatus: return try .encoded(engine.models)
    case .avatarModelsInstall:
      engine.models.installing = true
      return try .encoded(engine.models)
    case .avatarProviderKeySet:
      if let refusal = engine.refuseKey { throw refusal }
      let id = params["providerId"].string ?? ""
      let host = params["endpoint"].string.flatMap(AvatarFaceModel.keyHost(of:)) ?? ""
      let stored = imageProvider(id, needsKey: true, endpoint: nil, keyHosts: [host])
      engine.providers = engine.providers.map { $0.id == id ? stored : $0 }
      return try .encoded(AvatarProviderKeyResult(provider: stored))
    case .avatarProviderKeyClear:
      let cleared = imageProvider(params["providerId"].string ?? "", needsKey: true, endpoint: nil)
      return try .encoded(AvatarProviderKeyResult(provider: cleared))
    case .avatarFramesGenerate:
      return try .encoded(AvatarBuildResult(avatar: avatar(build: AvatarBuild(state: "building"))))
    default: throw ClientFailure.invalidFrame
    }
  }
  await client.avatarFace.refresh(through: client)
  let model = AvatarFaceModel(client: client, selectedAvatar: { client.avatars.avatar("a1") })
  return (client, model, engine)
}

@MainActor @Test func theSectionOffersTheModelsFirstThenTheFaceAndFollowsTheEnginesEvents() async {
  let (client, model, engine) = await bench()
  #expect(model.state.action == .installModels)
  #expect(model.state.button == "Install the face models")
  #expect(model.state.caption.hasSuffix("They are about 29 MB."))
  await model.perform()
  #expect(engine.requests.last?.method == .avatarModelsInstall)
  #expect(model.state.caption == "Installing the face models")
  #expect(model.state.action == .none)
  // The engine tells the step, and then that the models are there.
  client.avatarFace.apply(
    AvatarModelsStatus(
      models: [AvatarModel(id: "face-detector", installed: false)], installing: true))
  try? client.avatarFace.applyProgress(
    .encoded(AvatarModelsProgressEvent(stage: "face-detector", done: 1, total: 3)))
  #expect(model.state.caption == "Installing the face models (1 of 3)")
  #expect(model.state.progress?.done == 1)
  client.avatarFace.apply(
    AvatarModelsStatus(
      models: [AvatarModel(id: "face-detector", installed: true)], installing: false))
  #expect(model.state.action == .makeFace && model.state.button == "Make the face")
}

@MainActor @Test func theFaceIsMadeWithTheChosenProviderAndItsDefaultsAreNotSent() async {
  let (client, model, engine) = await bench()
  client.avatarFace.apply(AvatarModelsStatus(models: [], installing: false))
  #expect(model.provider?.id == "local")
  await model.perform()
  let sent = engine.params(.avatarFramesGenerate)
  #expect(sent?["providerId"].string == "local" && sent?["avatarId"].string == "a1")
  #expect(sent?["endpoint"] == nil || sent?["endpoint"] == .null)
  #expect(sent?["idempotencyKey"].string != nil)
  #expect(model.state.caption == "Making the face")
  // What the person wrote under "Advanced" is sent.
  model.endpoint = "http://192.168.0.5:8188"
  client.avatars.record(
    avatar(build: AvatarBuild(state: "failed", failure: "provider_unreachable")))
  #expect(model.state.action == .tryAgain && model.state.button == "Try again")
  await model.perform()
  #expect(engine.params(.avatarFramesGenerate)?["endpoint"].string == "http://192.168.0.5:8188")
}

@MainActor @Test func aKeyIsSentOnceStoredForItsAddressAndForgottenByTheScreen() async {
  let (client, model, engine) = await bench()
  client.avatarFace.apply(AvatarModelsStatus(models: [], installing: false))
  model.choose(client.avatarFace.providers[1])
  #expect(model.needsKey && !model.hasKey)
  #expect(model.state.caption == AvatarFaceState.needsKey && !model.state.enabled)
  model.endpoint = "https://images.example.com/v1"
  model.keyText = "sk-not-a-real-key"
  await model.saveKey()
  let sent = engine.params(.avatarProviderKeySet)
  #expect(sent?["key"].string == "sk-not-a-real-key")
  #expect(sent?["endpoint"].string == "https://images.example.com/v1")
  #expect(model.keyText.isEmpty, "the screen keeps nothing of the key")
  #expect(model.keyFieldGeneration > 0, "and draws a new field, whose undo history holds none")
  #expect(model.hasKey && model.state.enabled && model.state.action == .makeFace)
  await model.clearKey()
  #expect(engine.requests.last?.method == .avatarProviderKeyClear)
  #expect(!model.hasKey)
}

@MainActor @Test func aKeyTheEngineRefusedIsGoneFromTheScreenAndTheEnginesWordsAreShown() async {
  let (client, model, engine) = await bench()
  model.choose(client.avatarFace.providers[1])
  engine.refuseKey = .remote(ErrorKind.invalid_params.rawValue, "The key cannot be used")
  model.endpoint = "https://images.example.com/v1"
  model.keyText = "sk bad"
  await model.saveKey()
  #expect(model.keyText.isEmpty, "a refused key is typed again, not kept")
  #expect(model.failure != nil && !model.busy)
}

@MainActor @Test func anAddressIsStoredUnderItsHostAndPortAsInTheSharedVector() throws {
  let vector = try ContractVector.load("avatar-face")
  for entry in ContractVector.cases(vector, "hostKeys") {
    let address = try need(entry["address"].string, "address")
    #expect(AvatarFaceModel.keyHost(of: address) == entry["key"].string, "\(address)")
  }
}

@MainActor @Test func theDisclosureSaysWhatTheProviderReceivesAndItsTerms() async {
  let (client, model, _) = await bench()
  #expect(model.disclosure == "Nothing leaves your computers. Terms: Terms of local.")
  model.choose(client.avatarFace.providers[1])
  #expect(
    model.disclosure
      == "This service receives the picture and the instructions. Terms: Terms of cloud.")
}

@MainActor @Test func aProviderThatLeftTheCatalogueTakesWhatWasTypedForItWithIt() async {
  let (client, model, engine) = await bench()
  model.choose(client.avatarFace.providers[1])
  model.endpoint = "https://images.example.com/v1"
  model.modelName = "gpt-image"
  model.keyText = "sk-typed-for-the-cloud"
  engine.providers = [engine.providers[0]]
  await model.refresh()
  #expect(model.provider?.id == "local")
  #expect(model.endpoint.isEmpty && model.modelName.isEmpty && model.keyText.isEmpty)
}

@MainActor @Test func theRowsWordsAndTheDisclosureAreTheSharedVectors() throws {
  let vector = try ContractVector.load("avatar-face")
  let labels = vector["labels"]
  #expect(labels["imageService"].string == AvatarFaceState.imageService)
  #expect(labels["keyStored"].string == AvatarFaceState.keyStored)
  #expect(labels["keyAsked"].string == AvatarFaceState.keyAsked)
  #expect(labels["saveKey"].string == AvatarFaceState.saveKey)
  #expect(labels["removeKey"].string == AvatarFaceState.removeKey)
  #expect(labels["advanced"].string == AvatarFaceState.advanced)
  #expect(labels["address"].string == AvatarFaceState.address)
  #expect(labels["model"].string == AvatarFaceState.model)
  for entry in ContractVector.cases(vector, "disclosures") {
    let sends = (entry["sends"].array ?? []).compactMap(\.string)
    #expect(
      AvatarFaceState.disclosure(
        sends: sends, license: entry["license"].string ?? "",
        commercialUse: entry["commercialUse"].bool)
        == entry["text"].string)
  }
}

@MainActor @Test func emptyModelsWithAFailureIsNotInstalledAndOffersNoBuild() async {
  let (client, model, _) = await bench()
  client.avatarFace.apply(
    AvatarModelsStatus(models: [], installing: false, failure: "build_program_missing"))
  #expect(model.state.caption == AvatarBuildText.failure("build_program_missing"))
  #expect(model.state.action != .makeFace && model.state.action != .tryAgain)
}

@MainActor @Test func removingTheKeyAtTheDefaultAddressSendsThatAddress() async {
  let (client, model, engine) = await bench()
  let defaultEndpoint = "https://images.example.com/v1"
  engine.providers = [
    imageProvider(
      "cloud", needsKey: true, endpoint: defaultEndpoint,
      keyHosts: ["images.example.com:443", "custom.example.com:443"])
  ]
  await model.refresh()
  #expect(model.hasKey)
  await model.clearKey()
  #expect(engine.params(.avatarProviderKeyClear)?["endpoint"].string == defaultEndpoint)
}

@MainActor @Test func advancedAddressAndModelCanBeEmptiedAndResetWhenSwitchingProvider() async {
  let (client, model, engine) = await bench()
  engine.providers = [
    imageProvider(
      "cloud", needsKey: true, endpoint: "https://images.example.com/v1", model: "default-model"),
    imageProvider(
      "other", needsKey: true, endpoint: "https://other.example.com/v1", model: "other-model"),
  ]
  await model.refresh()
  #expect(model.endpointShown == "https://images.example.com/v1")
  #expect(model.modelShown == "default-model")

  model.endpoint = ""
  model.modelName = ""
  #expect(model.endpointShown.isEmpty && model.modelShown.isEmpty)

  model.choose(client.avatarFace.providers[1])
  #expect(model.endpointShown == "https://other.example.com/v1")
  #expect(model.modelShown == "other-model")
}

/// Delays one `refresh` request so a newer change can land while it is in flight.
@MainActor private func holdRequest(
  _ held: RequestMethod, returning stale: JsonValue, on client: EngineClient
) -> (started: HeldGate, release: HeldGate) {
  let base = client.requestStub
  let started = HeldGate()
  let release = HeldGate()
  client.requestStub = { method, params in
    if method == held {
      await started.open()
      await release.wait()
      return stale
    }
    guard let base else { throw ClientFailure.invalidFrame }
    return try await base(method, params)
  }
  return (started, release)
}

@MainActor @Test func aStaleRefreshDoesNotOverwriteANewerKeyChange() async throws {
  let (client, model, engine) = await bench()
  let stale = try JsonValue.encoded(AvatarProvidersResult(providers: engine.providers))
  let gate = holdRequest(.avatarProviders, returning: stale, on: client)
  model.choose(client.avatarFace.providers[1])
  model.endpoint = "https://images.example.com/v1"

  let refresh = Task { await model.refresh() }
  await gate.started.wait()
  model.keyText = "sk-fresh-key"
  await model.saveKey()
  #expect(model.hasKey)

  await gate.release.open()
  await refresh.value
  #expect(model.hasKey)
}

@MainActor @Test func aStaleRefreshDoesNotOverwriteAnInstallInProgress() async throws {
  let (client, model, engine) = await bench()
  let stale = try JsonValue.encoded(engine.models)
  let gate = holdRequest(.avatarModelsStatus, returning: stale, on: client)

  let refresh = Task { await model.refresh() }
  await gate.started.wait()
  await model.installModels()
  try client.avatarFace.applyProgress(
    .encoded(AvatarModelsProgressEvent(stage: "face-detector", done: 1, total: 3)))
  #expect(model.state.action == .none && model.state.progress?.done == 1)

  await gate.release.open()
  await refresh.value
  #expect(client.avatarFace.models?.installing == true)
  #expect(model.state.action == .none)
  #expect(model.state.caption == "Installing the face models (1 of 3)")
}

@MainActor @Test func cancelInFlightDropsAStaleRefreshReply() async throws {
  let (client, model, engine) = await bench()
  let stale = try JsonValue.encoded(AvatarProvidersResult(providers: [engine.providers[0]]))
  let gate = holdRequest(.avatarProviders, returning: stale, on: client)

  let refresh = Task { await model.refresh() }
  await gate.started.wait()
  client.avatarFace.cancelInFlight()
  await gate.release.open()
  await refresh.value
  #expect(client.avatarFace.providers.count == 2)
}

private func changedEvent(
  _ avatarId: String, avatar: Avatar? = nil, binding: AvatarBinding? = nil, removed: Bool? = nil
) -> AvatarChangedEvent {
  AvatarChangedEvent(
    eventId: "ev-\(avatarId)", at: "2026-12-01T10:00:01Z", avatarId: avatarId, avatar: avatar,
    binding: binding, removed: removed)
}

@MainActor @Test func aLateFaceOrRenameReplyDoesNotOverwriteOrResurrectAnEvent() async throws {
  let (client, model, _) = await bench()
  client.avatarFace.apply(AvatarModelsStatus(models: [], installing: false))
  let building = try JsonValue.encoded(
    AvatarBuildResult(avatar: avatar(build: AvatarBuild(state: "building"))))
  let buildGate = holdRequest(.avatarFramesGenerate, returning: building, on: client)

  let making = Task { await model.perform() }
  await buildGate.started.wait()
  client.avatars.apply(
    changedEvent(
      "a1", avatar: avatar(build: AvatarBuild(state: "failed", failure: "provider_unreachable"))))
  await buildGate.release.open()
  await making.value
  #expect(client.avatars.avatar("a1")?.build?.state == "failed")
  #expect(model.state.action == .tryAgain)

  let renamed = try JsonValue.encoded(
    AvatarRenameResult(
      avatar: Avatar(
        avatarId: "a1", name: "Renamed", kind: "uploaded",
        sourceHash: String(repeating: "a", count: 64), createdAt: "2026-12-01T10:00:00Z")))
  let renameGate = holdRequest(.avatarRename, returning: renamed, on: client)
  let renaming = Task { try await client.avatars.rename("a1", to: "Renamed", through: client) }
  await renameGate.started.wait()
  client.avatars.apply(changedEvent("a1", removed: true))
  await renameGate.release.open()
  _ = try await renaming.value
  #expect(client.avatars.avatar("a1") == nil)
}

@MainActor @Test func aLateInstallReplyDoesNotOverwriteANewerModelsEvent() async throws {
  let (client, model, engine) = await bench()
  var installing = engine.models
  installing.installing = true
  let gate = holdRequest(.avatarModelsInstall, returning: try .encoded(installing), on: client)

  let install = Task { await model.perform() }
  await gate.started.wait()
  try client.avatarFace.applyStatus(
    .encoded(
      AvatarModelsStatus(
        models: [AvatarModel(id: "face-detector", installed: true)], installing: false)))
  await gate.release.open()
  await install.value
  #expect(client.avatarFace.models?.installing == false)
  #expect(model.state.action == .makeFace)
}

@MainActor @Test func aListReplyKeepsEventsThatArrivedWhileItWasInFlight() async throws {
  let (client, _, _) = await bench()
  let staleList = try JsonValue.encoded(
    AvatarListResult(avatars: [avatar(build: AvatarBuild(state: "building"))], bindings: []))
  let gate = holdRequest(.avatarList, returning: staleList, on: client)

  let refresh = Task { try await client.avatars.refresh(from: client) }
  await gate.started.wait()
  let added = Avatar(
    avatarId: "a2", name: "Noor", kind: "uploaded", sourceHash: String(repeating: "b", count: 64),
    createdAt: "2026-12-01T10:00:00Z")
  let bound = AvatarBinding(
    workspaceId: "w1", avatarId: "a1", harness: "claude", persona: "", revision: "1")
  client.avatars.apply(
    changedEvent("a1", avatar: avatar(build: AvatarBuild(state: "ready")), binding: bound))
  client.avatars.apply(changedEvent("a2", avatar: added))
  await gate.release.open()
  try await refresh.value

  #expect(client.avatars.binding(for: "w1")?.avatarId == "a1")
  #expect(client.avatars.avatar("a1")?.build?.state == "ready")
  #expect(client.avatars.avatar("a2")?.name == "Noor")

  let withBoth = try JsonValue.encoded(
    AvatarListResult(avatars: [avatar(), added], bindings: [bound]))
  let deleteGate = holdRequest(.avatarList, returning: withBoth, on: client)
  let second = Task { try await client.avatars.refresh(from: client) }
  await deleteGate.started.wait()
  client.avatars.apply(changedEvent("a2", removed: true))
  await deleteGate.release.open()
  try await second.value
  #expect(client.avatars.avatar("a2") == nil)
}
