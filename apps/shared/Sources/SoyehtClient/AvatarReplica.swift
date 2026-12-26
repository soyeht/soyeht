import Foundation
import Observation
import SoyehtProtocol

/// What the engine says of the avatars (contract 19): the library, and the avatar each open
/// workspace has. The client reads it with `avatar.list` when it connects and follows
/// `avatar.changed`; it owns no connection.
@MainActor @Observable
public final class AvatarReplica: ClientReplica {
  /// Every avatar of the library, oldest first.
  public private(set) var avatars: [Avatar] = []
  /// The binding of each open workspace that has an avatar, by workspace.
  public private(set) var bindings: [String: AvatarBinding] = [:]
  /// The last step the engine reported for each avatar being built; forgotten when the avatar is
  /// not being built any more.
  private(set) var steps: [String: AvatarBuildStep] = [:]

  /// Reads the library and the bindings from an engine that offers `avatars`.
  func load(from client: EngineClient) async throws {
    guard client.engineOffers(.avatars) else { return }
    try await refresh(from: client)
  }

  /// Reads the library and the bindings directly from the engine.
  func refresh(from client: EngineClient) async throws {
    load(
      try await client.request(.avatarList, .encoded(AvatarListParams()))
        .decoded(AvatarListResult.self))
  }

  /// The list replaces the library. A binding it lists replaces the one held only when its
  /// revision is higher: the answer may have been read before an `avatar.changed` that was applied.
  func load(_ result: AvatarListResult) {
    avatars = result.avatars
    steps = steps.filter { isBuilding($0.key) }
    let held = bindings
    bindings = Dictionary(
      result.bindings.map { listed in
        let known = held[listed.workspaceId]
        let keep = known.map { Self.revision($0.revision, exceeds: listed.revision) } ?? false
        return (listed.workspaceId, keep ? known ?? listed : listed)
      }
    ) { _, last in last }
  }

  func apply(_ params: JsonValue) throws {
    apply(try params.decoded(AvatarChangedEvent.self))
  }

  /// `avatar.build.progress`: what the engine is doing for an avatar and how far. Heard after the
  /// avatar's build ended, it is no step of a build that runs.
  func applyProgress(_ params: JsonValue) throws {
    let event = try params.decoded(AvatarBuildProgressEvent.self)
    guard isBuilding(event.avatarId) else { return }
    steps[event.avatarId] = AvatarBuildStep(
      stage: event.stage, done: Int(event.done), total: Int(event.total))
  }

  private func isBuilding(_ avatarId: String) -> Bool {
    avatar(avatarId)?.build?.state == "building"
  }

  /// What a pane says in place of the face of an avatar this device has no package for.
  public func faceCaption(for avatarId: String) -> String {
    AvatarBuildText.caption(build: avatar(avatarId)?.build, step: steps[avatarId])
  }

  func apply(_ event: AvatarChangedEvent) {
    if event.removed == true {
      remove(event.avatarId)
      return
    }
    if let avatar = event.avatar { record(avatar) }
    if let binding = event.binding { record(binding) }
  }

  /// An avatar the engine deleted.
  func remove(_ avatarId: String) {
    avatars.removeAll { $0.avatarId == avatarId }
    steps[avatarId] = nil
  }

  /// An avatar the engine made or changed: the call's own answer and `avatar.changed` say the
  /// same thing, and whichever arrives second changes nothing.
  func record(_ avatar: Avatar) {
    if avatar.build?.state != "building" { steps[avatar.avatarId] = nil }
    if let index = avatars.firstIndex(where: { $0.avatarId == avatar.avatarId }) {
      avatars[index] = avatar
    } else {
      avatars.append(avatar)
    }
  }

  func record(_ binding: AvatarBinding) {
    if isNewer(binding, than: bindings[binding.workspaceId]) {
      bindings[binding.workspaceId] = binding
    }
  }

  /// A binding replaces the one held only when its revision is higher: an event that was
  /// replayed late must not undo what the client has read since.
  private func isNewer(_ binding: AvatarBinding, than held: AvatarBinding?) -> Bool {
    guard let held else { return true }
    return Self.revision(binding.revision, exceeds: held.revision)
  }

  /// Revisions are decimal strings that grow without a limit: by length, then by digits.
  static func revision(_ a: String, exceeds b: String) -> Bool {
    a.count != b.count ? a.count > b.count : a > b
  }

  func forget(_ workspaceId: String) { bindings[workspaceId] = nil }

  func reset() {
    avatars = []
    bindings = [:]
    steps = [:]
  }

  func cancelInFlight() {}

  public func binding(for workspaceId: String) -> AvatarBinding? { bindings[workspaceId] }

  /// The binding behind `pane` when it is its workspace's avatar pane: the chief agent pane of a
  /// workspace that has an avatar (contract 19 section 6).
  public func binding(of pane: Pane) -> AvatarBinding? {
    AvatarPaneRule.isChiefAgent(pane) ? bindings[pane.workspaceId] : nil
  }

  public func avatar(_ avatarId: String) -> Avatar? {
    avatars.first { $0.avatarId == avatarId }
  }
}
