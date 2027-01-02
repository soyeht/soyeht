import Foundation
import Observation
import SoyehtProtocol

/// What the engine says of what making a face needs (contract 19 sections 9 and 11): the image
/// providers of its catalogue, with whether it holds a key for each, and the face models on its
/// computer. Read when the client connects and followed through `avatar.models.changed` and
/// `avatar.models.progress`; it owns no connection. A key is never held here: the screen sends it
/// and forgets it, and `keySet` is what comes back.
@MainActor @Observable
public final class AvatarFaceReplica: ClientReplica {
  /// The catalogue, in the order a screen lists it. Empty for an engine that does not have it.
  public private(set) var providers: [AvatarImageProvider] = []
  /// The face models; nil until the engine said, and for an engine that does not have the call.
  public private(set) var models: AvatarModelsStatus?
  /// The last step of an install that runs.
  private(set) var modelStep: AvatarBuildStep?
  @ObservationIgnored private var providersVersion: UInt64 = 0
  @ObservationIgnored private var modelsVersion: UInt64 = 0

  /// Reads the catalogue and the models from an engine that offers `avatars`. An older engine
  /// that does not know the calls leaves the screen without a face section's actions.
  func load(from client: EngineClient) async {
    guard client.engineOffers(.avatars) else { return }
    await refresh(through: client)
  }

  func refresh(through client: EngineClient) async {
    do {
      let providersAt = providersVersion
      let fetched = try await client.request(.avatarProviders, .encoded(AvatarProvidersParams()))
        .decoded(AvatarProvidersResult.self).providers
      if providersVersion == providersAt {
        providers = fetched
        providersVersion &+= 1
      }
      let modelsAt = modelsVersion
      let status = try await client.request(
        .avatarModelsStatus, .encoded(AvatarModelsStatusParams())
      ).decoded(AvatarModelsStatus.self)
      if modelsVersion == modelsAt {
        apply(status)
      }
    } catch {
      ClientDiagnostics.reportOnce("avatar_face_not_read", key: "load", error: error)
    }
  }

  func applyStatus(_ params: JsonValue) throws {
    apply(try params.decoded(AvatarModelsStatus.self))
  }

  /// `avatar.models.progress`: a step of an install that runs.
  func applyProgress(_ params: JsonValue) throws {
    let event = try params.decoded(AvatarModelsProgressEvent.self)
    guard models?.installing == true else { return }
    modelStep = AvatarBuildStep(stage: event.stage, done: Int(event.done), total: Int(event.total))
  }

  func apply(_ status: AvatarModelsStatus) {
    modelsVersion &+= 1
    models = status
    if !status.installing { modelStep = nil }
  }

  func record(_ provider: AvatarImageProvider) {
    providersVersion &+= 1
    if let index = providers.firstIndex(where: { $0.id == provider.id }) {
      providers[index] = provider
    } else {
      providers.append(provider)
    }
  }

  public func provider(_ id: String) -> AvatarImageProvider? { providers.first { $0.id == id } }

  func reset() {
    providersVersion &+= 1
    modelsVersion &+= 1
    providers = []
    models = nil
    modelStep = nil
  }

  func cancelInFlight() {
    providersVersion &+= 1
    modelsVersion &+= 1
  }
}

extension AvatarFaceReplica {
  /// Installs the ONNX Runtime and the face models on the engine's computer, which only the
  /// person's press of the button asks for. The answer says the install runs; its end is
  /// `avatar.models.changed`.
  public func installModels(through client: EngineClient) async throws {
    let modelsAt = modelsVersion
    let status = try await client.request(
      .avatarModelsInstall, .encoded(AvatarModelsInstallParams())
    ).decoded(AvatarModelsStatus.self)
    // An install that ended already has said so with its event.
    if modelsVersion == modelsAt { apply(status) }
  }

  /// Gives the engine the person's key for `providerId` at `endpoint` (the entry's own address
  /// when nil). The key goes in this one request, over the paired channel; nothing keeps it.
  public func setKey(
    _ key: String, for providerId: String, endpoint: String?, through client: EngineClient
  ) async throws {
    let params = AvatarProviderKeySetParams(providerId: providerId, endpoint: endpoint, key: key)
    record(
      try await client.request(.avatarProviderKeySet, .encoded(params))
        .decoded(AvatarProviderKeyResult.self).provider)
  }

  /// Forgets the key the engine holds for `providerId` at `endpoint`, or at every address when nil.
  public func clearKey(
    for providerId: String, endpoint: String?, through client: EngineClient
  ) async throws {
    let params = AvatarProviderKeyClearParams(providerId: providerId, endpoint: endpoint)
    record(
      try await client.request(.avatarProviderKeyClear, .encoded(params))
        .decoded(AvatarProviderKeyResult.self).provider)
  }

  /// Asks the engine to make the face of `avatarId` from its picture with `providerId`, and
  /// builds the package from what it makes. The answer says the build runs; its steps are
  /// `avatar.build.progress` and its end is `avatar.changed`.
  public func makeFace(
    of avatarId: String, providerId: String, endpoint: String?, model: String?,
    through client: EngineClient
  ) async throws {
    let params = AvatarFramesGenerateParams(
      avatarId: avatarId, providerId: providerId, endpoint: endpoint, model: model,
      idempotencyKey: UUID().uuidString)
    let started = client.avatars.changes.count
    let avatar = try await client.mutation(.avatarFramesGenerate, params)
      .decoded(AvatarBuildResult.self).avatar
    client.avatars.record(avatar, since: started)
  }
}
