import Foundation
import Observation
import SoyehtAvatar
import SoyehtProtocol

/// One range of a package file, as `avatar.package.read` answers it.
struct AvatarPackageChunk: Sendable, Equatable {
  /// The size of the whole file, so the reader knows when it has all of it.
  var size: UInt64
  var data: Data
}

/// How the bytes of a package come from the engine. `EnginePackageReader` is the one that does; a
/// test passes its own.
@MainActor protocol AvatarPackageReading: AnyObject, Sendable {
  func readPackageRange(
    avatarId: String, packageHash: String, path: String, offset: UInt64, length: Int
  ) async throws -> AvatarPackageChunk
}

/// What a relay of the avatar to another device asks of this one: where the package of an avatar is,
/// brought up to date first. The phone carries the avatar to the watch with the package it holds
/// (contract 19 section 8). `AvatarPackageLibrary` is the provider; a test of a relay passes its own.
@MainActor public protocol AvatarPackageProviding: AnyObject {
  /// The folder of the package of `avatarId` that this device holds after asking the engine for a
  /// newer one: the one the engine has ready now, or, when the engine cannot be asked or cannot
  /// send it, the one this device held before. Nil when the avatar has no package anywhere this
  /// device can reach. The folder is the avatar panes' (`AvatarFaces`), `avatar.json` and the
  /// pictures it lists, kept whole.
  func currentAvatarPackageFolder(_ avatarId: String) async throws -> URL?
}

/// Why a package was not fetched. Each is a kind and never a path or a message.
enum AvatarPackageFetchFailure: Error, Equatable {
  /// The avatar has no ready package to fetch.
  case notReady
  /// The engine's answer is not the one asked for.
  case badAnswer
  /// The engine is another machine's: its packages are not kept on this computer.
  case remoteEngine
  /// The engine has another package now: the one that was being read is gone. Nothing was kept.
  case superseded
}

/// The packages of the avatars on this device (contract 19 section 8). The engine builds a package
/// and keeps it; a device that draws the avatar, or relays it to a watch, brings it here once and
/// again when the engine has a newer one. A package is read in ranges, each file checked against
/// the listing the engine gave, and the whole against the hash the listing is named by
/// (`AvatarPackageFetch`); it is kept only when all of it checks out.
///
/// One package is fetched at a time, and a fetch, an install, a removal and a prune never run
/// together: they take turns on one chain, so a request lane that holds two requests is never
/// flooded and a folder is never removed while it is being written.
@MainActor @Observable public final class AvatarPackageLibrary: AvatarPackageProviding {
  /// A fetch that is running: one for each avatar, whichever package it is after.
  private struct Running {
    var hash: String
    var task: Task<Bool, any Error>
  }

  /// Bumped whenever an avatar's kept face package changes, so observers like the watch relay
  /// republish the workspace list.
  private var faceVersions: [String: UInt64] = [:]
  /// The package hash whose download failed for good, per avatar, until retried or replaced.
  private var failed: [String: String] = [:]
  @ObservationIgnored private var running: [String: Running] = [:]
  /// The fetches that are queued, running or waiting to retry, by avatar and package: a newer
  /// package of an avatar is a fetch of its own.
  @ObservationIgnored private var fetching: [String: (id: UUID, task: Task<Void, Never>)] = [:]
  /// The end of the chain the fetches and the changes of the folder take turns on.
  @ObservationIgnored private var tail: Task<Void, Never> = Task {}
  @ObservationIgnored private var swept = false
  /// The client whose engine the packages come from, known once it settles its avatars.
  @ObservationIgnored private weak var client: EngineClient?
  /// Told the avatar whose package was kept, so a pane that draws it draws the new one.
  @ObservationIgnored var onKept: (@MainActor (String) -> Void)?
  /// The wait before the first retry of a fetch that failed for a reason that may pass; it doubles.
  @ObservationIgnored var retryBase = Duration.milliseconds(ClientPolicy.packageFetchRetryBaseMs)

  /// Where the device keeps packages, read at each use: the app installs the faces' folder once.
  @ObservationIgnored var faces: @MainActor () -> AvatarFaces
  /// Whether the engine is this computer's own. The packages kept here are this computer's: the
  /// avatar list of a remote engine never prunes or forgets them, and none is fetched for it
  /// (contract 22, section 7).
  @ObservationIgnored var isLocal = true

  func faceVersion(for avatarId: String) -> UInt64 { faceVersions[avatarId, default: 0] }
  /// Whether bringing the face package of `avatarId` to this device failed for good.
  func fetchFailed(for avatarId: String) -> Bool { failed[avatarId] != nil }
  /// Where a pane draws the face from: none for a remote engine's avatars.
  var drawnFaces: AvatarFaces? { isLocal ? faces() : nil }
  private var store: AvatarPackageStore { AvatarPackageStore(faces: faces()) }

  init(faces: @escaping @MainActor () -> AvatarFaces = { AvatarVoiceKit.installed.faces }) {
    self.faces = faces
  }

  /// Runs `work` after everything queued before it, and answers what it answers.
  private func inTurn<T: Sendable>(_ work: @escaping @MainActor () async throws -> T) async throws
    -> T
  {
    let previous = tail
    let task = Task { @MainActor in
      await previous.value
      // Stopped while it waited for its turn: it does not start.
      try Task.checkCancellation()
      return try await work()
    }
    tail = Task { _ = await task.result }
    // A cancelled caller cancels the turn it waits for: the task above is no child of it.
    return try await withTaskCancellationHandler {
      try await task.value
    } onCancel: {
      task.cancel()
    }
  }

  /// Whether nothing is queued, running or waiting to retry.
  var isIdle: Bool { fetching.isEmpty && running.isEmpty }

  /// The client stops: what is queued or waiting to retry ends, and the fetch that is running is
  /// cancelled. Nothing is left that would ask a client that is gone.
  func stop() {
    cancelFetches { _ in true }
  }

  private func cancelFetches(where drop: (String) -> Bool) {
    for key in fetching.keys {
      let avatarId = String(key.prefix { $0 != "/" })
      if drop(avatarId) { fetching.removeValue(forKey: key)?.task.cancel() }
    }
    for (avatarId, current) in running where drop(avatarId) {
      current.task.cancel()
    }
  }

  /// As `inTurn`, for a change that cannot fail.
  private func inTurn(_ work: @escaping @MainActor () async -> Void) async {
    let previous = tail
    let task = Task { @MainActor in
      await previous.value
      await work()
    }
    tail = task
    await task.value
  }

  /// The hash of the package kept for `avatarId`, or nil when none is. Read off the main actor.
  func keptHash(for avatarId: String) async -> String? {
    await Self.keptHash(of: avatarId, in: store)
  }

  @concurrent private static func keptHash(of avatarId: String, in store: AvatarPackageStore) async
    -> String?
  {
    store.keptHash(for: avatarId)
  }

  /// The folder of the package kept for `avatarId`, with no request to the engine; nil when none is.
  /// This is where an avatar pane reads the face from.
  public func keptFolder(for avatarId: String) async -> URL? {
    guard isLocal else { return nil }
    return await keptHash(for: avatarId) == nil ? nil : store.folder(for: avatarId)
  }

  /// Brings what the device keeps up to date after the avatars changed. `listed` says the whole
  /// library has been read (a connection began), which is when the packages of avatars that are
  /// gone are forgotten: an event read before the library is not the library.
  func settle(in client: EngineClient, listed: Bool) {
    guard isLocal else { return }
    self.client = client
    onKept = { [weak client] avatarId in
      client.map { $0.avatarPanes.packageKept(for: avatarId, in: $0) }
    }
    guard client.engineOffers(.avatars) else { return }
    sweepOnce()
    if listed {
      failed.removeAll()
      let kept = Set(
        client.avatars.avatars
          .filter { $0.build == nil || $0.build?.state == Self.ready }
          .map(\.avatarId))
      forget(keeping: kept)
    }
    reconcile(
      avatars: client.avatars.avatars, bindings: Array(client.avatars.bindings.values),
      reader: EnginePackageReader(client))
  }

  /// Clears a failed download of `avatarId` and tries to bring its package again.
  func retry(_ avatarId: String) {
    failed.removeValue(forKey: avatarId)
    guard let client, isLocal, client.engineOffers(.avatars),
      let avatar = client.avatars.avatar(avatarId)
    else { return }
    reconcile(
      avatars: [avatar], bindings: Array(client.avatars.bindings.values),
      reader: EnginePackageReader(client))
  }

  /// What an install that did not finish left, removed once, before any fetch of this run: it is the
  /// only time a folder of an install is not one that is being written.
  private func sweepOnce() {
    guard !swept else { return }
    swept = true
    let store = store
    Task { await inTurn { await Self.sweep(store) } }
  }

  @concurrent private static func sweep(_ store: AvatarPackageStore) async {
    store.removeLeftovers()
  }

  public func currentAvatarPackageFolder(_ avatarId: String) async throws -> URL? {
    if let client, let avatar = client.avatars.avatar(avatarId) {
      if let build = avatar.build, build.state != Self.ready {
        await forget(avatarId).value
        return nil
      }
      do {
        try await bring(avatar, reader: EnginePackageReader(client))
      } catch {
        // The engine cannot be asked or cannot send it: what the device held still draws the face.
        if await keptFolder(for: avatarId) == nil { throw error }
      }
    }
    return await keptFolder(for: avatarId)
  }

  /// Brings the packages the device draws up to date: the avatars that open workspaces have. A
  /// fetch that fails for a reason that may pass (the connection, the disk) is tried again after
  /// a wait that doubles, a few times; any other is logged once and is tried again at the next
  /// change of the avatars or the next connection.
  func reconcile(
    avatars: [Avatar], bindings: [AvatarBinding], reader: any AvatarPackageReading
  ) {
    let bound = Set(bindings.map(\.avatarId))
    for avatar in avatars {
      if let build = avatar.build, build.state != Self.ready {
        forget(avatar.avatarId)
        continue
      }
      guard bound.contains(avatar.avatarId), let hash = avatar.build?.packageHash,
        avatar.build?.state == Self.ready
      else {
        failed.removeValue(forKey: avatar.avatarId)
        continue
      }
      if failed[avatar.avatarId] == hash { continue }
      failed.removeValue(forKey: avatar.avatarId)
      let key = avatar.avatarId + "/" + hash
      guard fetching[key] == nil else { continue }
      let id = UUID()
      fetching[key] = (
        id,
        Task {
          await self.bringWithRetries(avatar, hash: hash, reader: reader)
          if self.fetching[key]?.id == id { self.fetching[key] = nil }
        }
      )
    }
  }

  private func bringWithRetries(_ avatar: Avatar, hash: String, reader: any AvatarPackageReading)
    async
  {
    var wait = retryBase
    for attempt in 1...max(1, ClientPolicy.packageFetchAttempts) {
      do {
        try await bring(avatar, reader: reader)
        failed.removeValue(forKey: avatar.avatarId)
        return
      } catch {
        if Task.isCancelled || error is CancellationError { return }
        ClientDiagnostics.reportOnce(
          "avatar_package_not_fetched", key: avatar.avatarId + hash + String(attempt), error: error)
        guard Self.mayPass(error), attempt < ClientPolicy.packageFetchAttempts else {
          // A package that a newer one took the place of is not missed.
          if error as? AvatarPackageFetchFailure != .superseded { failed[avatar.avatarId] = hash }
          return
        }
        do {
          try await Task.sleep(for: wait)
        } catch {
          return  // the task was cancelled: the app is quitting
        }
        wait *= 2
      }
    }
  }

  /// A failure that may pass by itself: the connection, or the disk.
  private static func mayPass(_ error: any Error) -> Bool {
    (error as? ClientFailure)?.canRetry == true || error is CocoaError
  }

  /// Forgets the packages of the avatars that are not in `library`.
  @discardableResult
  func forget(keeping library: Set<String>) -> Task<Void, Never> {
    guard isLocal else { return Task {} }
    failed = failed.filter { library.contains($0.key) }
    cancelFetches { !library.contains($0) }
    let store = store
    return Task {
      await inTurn {
        for avatarId in await Self.prune(store, keeping: library) {
          self.faceVersions[avatarId, default: 0] &+= 1
          self.onKept?(avatarId)
        }
      }
    }
  }

  /// Forgets the package of an avatar the engine deleted or whose face is no longer ready.
  @discardableResult
  func forget(_ avatarId: String) -> Task<Void, Never> {
    guard isLocal else { return Task {} }
    failed.removeValue(forKey: avatarId)
    cancelFetches { $0 == avatarId }
    let store = store
    return Task {
      await inTurn {
        if await Self.remove(avatarId, from: store) {
          self.faceVersions[avatarId, default: 0] &+= 1
          self.onKept?(avatarId)
        }
      }
    }
  }

  @concurrent private static func prune(_ store: AvatarPackageStore, keeping: Set<String>) async
    -> [String]
  {
    store.prune(keeping: keeping)
  }

  @concurrent private static func remove(_ avatarId: String, from store: AvatarPackageStore) async
    -> Bool
  {
    store.remove(avatarId)
  }

  nonisolated static let ready = "ready"

  /// Brings the package `avatar` has ready to this device, unless it is kept already, and answers
  /// its hash; nil when the engine has none ready. A fetch already running for the same package is
  /// joined, not started again.
  @discardableResult
  func bring(_ avatar: Avatar, reader: any AvatarPackageReading) async throws -> String? {
    guard isLocal else { throw AvatarPackageFetchFailure.remoteEngine }
    guard let build = avatar.build, build.state == Self.ready, let hash = build.packageHash else {
      return nil
    }
    let id = avatar.avatarId
    if let current = running[id], current.hash == hash, !current.task.isCancelled {
      _ = try await current.task.value
      return hash
    }
    let store = store
    let task = Task { @MainActor in
      try await self.inTurn {
        if await Self.keptHash(of: id, in: store) == hash { return false }
        let files = try await Self.fetch(avatar: avatar, reader: reader)
        try Task.checkCancellation()
        try await Self.keep(files, hash: hash, for: id, in: store)
        return true
      }
    }
    running[id] = Running(hash: hash, task: task)
    defer { if running[id]?.task == task { running[id] = nil } }
    if try await task.value {
      faceVersions[id, default: 0] &+= 1
      onKept?(id)
    }
    failed.removeValue(forKey: id)
    return hash
  }

  @concurrent private static func keep(
    _ files: [AvatarPackageFileData], hash: String, for avatarId: String,
    in store: AvatarPackageStore
  ) async throws {
    try store.install(files, hash: hash, for: avatarId)
  }

  /// Reads every file of the package `avatar` has and checks all of it. The longest range the
  /// engine sends is `attachmentPayloadBytes`.
  @concurrent private static func fetch(avatar: Avatar, reader: any AvatarPackageReading)
    async throws
    -> [AvatarPackageFileData]
  {
    guard let build = avatar.build, build.state == ready, let hash = build.packageHash,
      let listed = build.files
    else { throw AvatarPackageFetchFailure.notReady }
    let entries = try listed.map {
      try AvatarPackageEntry(path: $0.path, wireBytes: $0.bytes, sha256: $0.sha256)
    }
    try AvatarPackageFetch.check(packageHash: hash, files: entries)
    var files: [AvatarPackageFileData] = []
    for entry in entries {
      var data = Data()
      while UInt64(data.count) < entry.bytes {
        try Task.checkCancellation()
        let want = Int(
          min(UInt64(ProtocolLimits.attachmentPayloadBytes), entry.bytes - UInt64(data.count)))
        let chunk: AvatarPackageChunk
        do {
          chunk = try await reader.readPackageRange(
            avatarId: avatar.avatarId, packageHash: hash, path: entry.path,
            offset: UInt64(data.count), length: want)
        } catch ClientFailure.remote(let kind, _, _) where kind == ErrorKind.stale_version.rawValue
        {
          throw AvatarPackageFetchFailure.superseded
        }
        guard chunk.size == entry.bytes, !chunk.data.isEmpty, chunk.data.count <= want else {
          throw AvatarPackageFetchFailure.badAnswer
        }
        data.append(chunk.data)
      }
      try AvatarPackageFetch.check(entry, data: data)
      files.append(AvatarPackageFileData(path: entry.path, data: data))
    }
    return files
  }
}

/// The engine of a client as the source of the bytes of a package. A fetch can outlive the client
/// it was started for (a phone makes a new one when it pairs again): it then finds the connection
/// gone.
@MainActor private final class EnginePackageReader: AvatarPackageReading {
  private weak var client: EngineClient?

  init(_ client: EngineClient) { self.client = client }

  func readPackageRange(
    avatarId: String, packageHash: String, path: String, offset: UInt64, length: Int
  ) async throws -> AvatarPackageChunk {
    guard let client else { throw ClientFailure.disconnected }
    let response = try await client.requestResponse(
      .avatarPackageRead,
      .encoded(
        AvatarPackageReadParams(
          avatarId: avatarId, packageHash: packageHash, path: path, offset: String(offset),
          length: String(length))))
    let result = try response.value.decoded(AvatarPackageReadResult.self)
    guard result.avatarId == avatarId, result.packageHash == packageHash, result.path == path,
      result.offset == String(offset), let size = UInt64(result.size),
      let attachment = response.attachment,
      attachment.reference.attachmentId == result.data.attachmentId
    else { throw ClientFailure.invalidFrame }
    return AvatarPackageChunk(size: size, data: attachment.bytes)
  }
}
