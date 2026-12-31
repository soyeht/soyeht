import Foundation
import Observation
import SoyehtProtocol

/// The face section of the avatar screen (contract 19 sections 9 to 11): which image provider
/// makes the face, its address and model under "Advanced", the provider's key, the face models on
/// the engine's computer, and the button that makes the face. The rules of what it says and offers
/// are `AvatarFaceState`; this model holds the person's choices and makes the calls.
///
/// Unlike the rest of the screen these are not a draft: they ask the engine at once, as adding a
/// picture does, because a key is stored where it is typed and a face takes minutes.
@MainActor @Observable public final class AvatarFaceModel {
  /// The avatar the screen has selected, if it is in the library.
  @ObservationIgnored private let selectedAvatar: () -> Avatar?
  @ObservationIgnored let client: EngineClient

  /// The provider the person picked, or nil for the first of the catalogue.
  private var pickedId: String?
  /// What the person typed under "Advanced", or nil while untouched (the entry's own).
  private var editedEndpoint: String?
  private var editedModel: String?
  public var endpoint: String {
    get { editedEndpoint ?? "" }
    set { editedEndpoint = newValue }
  }
  public var modelName: String {
    get { editedModel ?? "" }
    set { editedModel = newValue }
  }
  /// The key as it is typed. It is sent by `saveKey` and forgotten at once.
  public var keyText = ""
  /// Changes each time the key is forgotten, so that the screen makes a new field: a field that
  /// was typed in keeps what was typed in its undo history, and Undo must not bring a key back.
  public private(set) var keyFieldGeneration = 0
  public var advancedOpen = false
  public private(set) var busy = false
  /// Why the last call of this section did not happen, in the engine's words.
  public private(set) var failure: String?

  public init(client: EngineClient, selectedAvatar: @escaping () -> Avatar?) {
    self.client = client
    self.selectedAvatar = selectedAvatar
  }

  private var replica: AvatarFaceReplica { client.avatarFace }

  // MARK: What the person chose

  public var providers: [AvatarImageProvider] { replica.providers }
  public var provider: AvatarImageProvider? {
    pickedId.flatMap { replica.provider($0) } ?? replica.providers.first
  }

  /// The catalogue was read again: a provider the person picked that is not in it any more leaves
  /// the address, the model and the key typed for it, and the first of the catalogue is in use.
  public func reconcile() {
    guard let pickedId, replica.provider(pickedId) == nil else { return }
    self.pickedId = nil
    editedEndpoint = nil
    editedModel = nil
    forgetKey()
  }

  /// Reads the catalogue and the models again, as the screen appears: a key may have been set or
  /// cleared from another device meanwhile.
  public func refresh() async {
    await replica.refresh(through: client)
    reconcile()
  }

  public func choose(_ provider: AvatarImageProvider) {
    guard provider.id != self.provider?.id else { return }
    pickedId = provider.id
    editedEndpoint = nil
    editedModel = nil
    forgetKey()
    failure = nil
  }

  /// Empties the key field and makes the screen draw a new one.
  private func forgetKey() {
    keyText = ""
    keyFieldGeneration += 1
  }

  /// The address the engine will use: what the person typed, else the entry's own.
  private var address: String? {
    let typed = endpoint.trimmingCharacters(in: .whitespaces)
    return typed.isEmpty ? provider?.endpoint : typed
  }

  /// The address to send, or nil when the entry's own is meant.
  private var chosenEndpoint: String? {
    let typed = endpoint.trimmingCharacters(in: .whitespaces)
    return typed.isEmpty || typed == provider?.endpoint ? nil : typed
  }

  private var chosenModel: String? {
    let typed = modelName.trimmingCharacters(in: .whitespaces)
    return typed.isEmpty || typed == provider?.model ? nil : typed
  }

  public var needsKey: Bool { provider?.needsKey ?? false }

  /// The engine holds a key for this provider at the address in use.
  public var hasKey: Bool {
    guard let provider, let address, let host = Self.keyHost(of: address) else { return false }
    return provider.keyHosts.contains(host)
  }

  /// What a key is stored under: the address and the port, as the engine says it
  /// (`contracts/vectors/avatar-face.json`, "hostKeys").
  static func keyHost(of address: String) -> String? {
    guard let url = URL(string: address), let host = url.host?.lowercased(), !host.isEmpty else {
      return nil
    }
    let known = ["http": 80, "https": 443]
    guard let port = url.port ?? url.scheme.flatMap({ known[$0.lowercased()] }) else { return nil }
    return "\(host):\(port)"
  }

  /// What the provider receives and its terms, which the screen names before the first use.
  public var disclosure: String? {
    guard let provider else { return nil }
    return AvatarFaceState.disclosure(
      sends: provider.sends, license: provider.license.name,
      commercialUse: provider.license.commercialUse)
  }

  // MARK: What the section says and offers

  public var canSaveKey: Bool {
    needsKey && !keyText.trimmingCharacters(in: .whitespaces).isEmpty && !busy
  }

  var state: AvatarFaceState { AvatarFaceState(facts) }

  var facts: AvatarFaceFacts {
    var facts = AvatarFaceFacts()
    let avatar = selectedAvatar()
    facts.avatar = avatar != nil
    facts.build = avatar?.build
    facts.step = avatar.flatMap { client.avatars.steps[$0.avatarId] }
    facts.busy = busy
    if let status = replica.models {
      let missing = status.models.filter { !$0.installed }
      // An empty list with a failure means the builder could not report what is installed.
      let unread = status.models.isEmpty && status.failure != nil
      facts.models = .init(
        known: true, installed: !unread && missing.isEmpty, installing: status.installing,
        failure: status.failure ?? missing.compactMap(\.reason).first, step: replica.modelStep,
        bytes: missing.reduce(0) { $0 + (Int($1.bytes ?? "0") ?? 0) })
    }
    if let provider {
      facts.provider = .init(needsKey: provider.needsKey, keyForAddress: hasKey)
    }
    return facts
  }

  // MARK: The calls

  public func installModels() async {
    await run { try await self.replica.installModels(through: self.client) }
  }

  public func saveKey() async {
    guard let provider, canSaveKey else { return }
    let key = keyText.trimmingCharacters(in: .whitespaces)
    // The field is emptied as the key is sent, whatever the engine answers: one that was refused
    // is typed again, and nothing of a key stays on the screen.
    forgetKey()
    await run {
      try await self.replica.setKey(
        key, for: provider.id, endpoint: self.chosenEndpoint, through: self.client)
    }
  }

  public func clearKey() async {
    guard let provider else { return }
    // Send the address in use even when it is the provider's default: omitting it clears all keys.
    let endpoint = address
    await run {
      try await self.replica.clearKey(
        for: provider.id, endpoint: endpoint, through: self.client)
    }
  }

  /// "Make the face" and "Try again": the engine makes the pictures with the chosen provider and
  /// builds the package from them. Its steps and its end come as events.
  public func makeFace() async {
    guard let provider, let avatar = selectedAvatar() else { return }
    await run {
      try await self.replica.makeFace(
        of: avatar.avatarId, providerId: provider.id, endpoint: self.chosenEndpoint,
        model: self.chosenModel, through: self.client)
    }
  }

  @discardableResult
  private func run(_ call: () async throws -> Void) async -> Bool {
    guard !busy else { return false }
    busy = true
    failure = nil
    defer { busy = false }
    do {
      try await call()
      return true
    } catch {
      failure = error.localizedDescription
      return false
    }
  }

  /// Does what the offered action says.
  public func perform() async {
    switch state.action {
    case .installModels: await installModels()
    case .makeFace, .tryAgain: await makeFace()
    case .none: break
    }
  }
}

extension AvatarFaceModel {
  /// What the address field shows: what the person typed, else the entry's own.
  public var endpointShown: String { editedEndpoint ?? provider?.endpoint ?? "" }
  public var modelShown: String { editedModel ?? provider?.model ?? "" }
}
