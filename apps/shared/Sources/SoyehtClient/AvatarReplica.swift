import Foundation
import Observation
import SoyehtProtocol

/// When each avatar and each binding last changed here, so the answer of a call, which can be older
/// than an event applied while it was on its way, does not undo that event.
struct AvatarChanges {
  private(set) var count: UInt64 = 0
  private var floor: UInt64 = 0
  private var last: [String: UInt64] = [:]

  /// The avatar or the workspace `id` changed.
  mutating func note(_ id: String) {
    count &+= 1
    last[id] = count
  }

  /// Nothing asked before now is an answer for this connection.
  mutating func startAgain() {
    count &+= 1
    floor = count
    last = [:]
  }

  /// Whether `id` changed after the moment `started`.
  func changed(_ id: String, since started: UInt64) -> Bool {
    started < floor || last[id, default: 0] > started
  }

  func isOver(_ started: UInt64) -> Bool { started < floor }
}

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
  @ObservationIgnored private(set) var changes = AvatarChanges()

  /// Reads the library and the bindings from an engine that offers `avatars`.
  func load(from client: EngineClient) async throws {
    guard client.engineOffers(.avatars) else { return }
    try await refresh(from: client)
  }

  /// Reads the library and the bindings directly from the engine.
  func refresh(from client: EngineClient) async throws {
    let started = changes.count
    load(
      try await client.request(.avatarList, .encoded(AvatarListParams()))
        .decoded(AvatarListResult.self), since: started)
  }

  /// The list replaces the library and the bindings, except what changed after the list was asked
  /// for (`since`): that stays as its event left it, there or gone. Of two bindings the one with
  /// the higher revision stays.
  func load(_ result: AvatarListResult, since: UInt64? = nil) {
    let started = since ?? changes.count
    guard !changes.isOver(started) else { return }
    let held = avatars
    avatars = result.avatars.compactMap { listed in
      guard changes.changed(listed.avatarId, since: started) else { return listed }
      return held.first { $0.avatarId == listed.avatarId }
    }
    avatars += held.filter { avatar in
      changes.changed(avatar.avatarId, since: started)
        && !result.avatars.contains { $0.avatarId == avatar.avatarId }
    }
    steps = steps.filter { isBuilding($0.key) }
    var next = bindings.filter { changes.changed($0.key, since: started) }
    for listed in result.bindings {
      let id = listed.workspaceId
      if let known = bindings[id] {
        next[id] = Self.revision(known.revision, exceeds: listed.revision) ? known : listed
      } else if !changes.changed(id, since: started) {
        next[id] = listed
      }
    }
    bindings = next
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
    changes.note(avatarId)
    avatars.removeAll { $0.avatarId == avatarId }
    steps[avatarId] = nil
  }

  /// An avatar the engine made or changed: skipped when `since` predates a newer change to it.
  func record(_ avatar: Avatar, since started: UInt64? = nil) {
    if let started, changes.changed(avatar.avatarId, since: started) { return }
    changes.note(avatar.avatarId)
    if avatar.build?.state != "building" { steps[avatar.avatarId] = nil }
    if let index = avatars.firstIndex(where: { $0.avatarId == avatar.avatarId }) {
      avatars[index] = avatar
    } else {
      avatars.append(avatar)
    }
  }

  func record(_ binding: AvatarBinding) {
    if isNewer(binding, than: bindings[binding.workspaceId]) {
      changes.note(binding.workspaceId)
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

  func forget(_ workspaceId: String) {
    changes.note(workspaceId)
    bindings[workspaceId] = nil
  }

  func reset() {
    changes.startAgain()
    avatars = []
    bindings = [:]
    steps = [:]
  }

  func cancelInFlight() { changes.startAgain() }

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
