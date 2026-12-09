import Foundation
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
@MainActor protocol AvatarPackageReading: AnyObject {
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
  /// The engine has another package now: the one that was being read is gone. Nothing was kept.
  case superseded
}

/// The packages of the avatars on this device (contract 19 section 8). The engine builds a package
/// and keeps it; a device that draws the avatar, or relays it to a watch, brings it here once and
/// again when the engine has a newer one. A package is read in ranges, each file checked against
/// the listing the engine gave, and the whole against the hash the listing is named by
/// (`AvatarPackageFetch`); it is kept only when all of it checks out.
@MainActor public final class AvatarPackageLibrary: AvatarPackageProviding {
  /// A fetch that is running: one for each avatar, whichever package it is after.
  private struct Running {
    var hash: String
    var task: Task<Void, any Error>
  }

  private var running: [String: Running] = [:]
  /// The client whose engine the packages come from, known once it settles its avatars.
  private weak var client: EngineClient?
  /// Told the avatar whose package was kept, so a pane that draws it draws the new one.
  var onKept: (@MainActor (String) -> Void)?

  /// Where the device keeps packages, read at each use: the app installs the faces' folder once.
  var faces: @MainActor () -> AvatarFaces
  private var store: AvatarPackageStore { AvatarPackageStore(faces: faces()) }

  init(faces: @escaping @MainActor () -> AvatarFaces = { AvatarVoiceKit.installed.faces }) {
    self.faces = faces
  }

  /// The hash of the package kept for `avatarId`, or nil when none is.
  func keptHash(for avatarId: String) -> String? { store.keptHash(for: avatarId) }

  /// The folder of the package kept for `avatarId`, with no request to the engine; nil when none is.
  /// This is where an avatar pane reads the face from.
  public func keptFolder(for avatarId: String) -> URL? {
    store.keptHash(for: avatarId) == nil ? nil : store.folder(for: avatarId)
  }

  /// Brings what the device keeps up to date after the avatars changed. `listed` says the whole
  /// library has been read (a connection began), which is when the packages of avatars that are
  /// gone are forgotten: an event read before the library is not the library.
  func settle(in client: EngineClient, listed: Bool) {
    self.client = client
    onKept = { [weak client] avatarId in client?.avatarPanes.packageKept(for: avatarId) }
    guard client.engineOffers(.avatars) else { return }
    if listed { forget(keeping: Set(client.avatars.avatars.map(\.avatarId))) }
    reconcile(
      avatars: client.avatars.avatars, bindings: Array(client.avatars.bindings.values),
      reader: EnginePackageReader(client))
  }

  public func currentAvatarPackageFolder(_ avatarId: String) async throws -> URL? {
    if let client, let avatar = client.avatars.avatar(avatarId) {
      do {
        try await bring(avatar, reader: EnginePackageReader(client))
      } catch {
        // The engine cannot be asked or cannot send it: what the device held still draws the face.
        if keptFolder(for: avatarId) == nil { throw error }
      }
    }
    return keptFolder(for: avatarId)
  }

  /// Brings the packages the device draws up to date: the avatars that open workspaces have, and
  /// forgets those of avatars the library no longer holds. A fetch that fails is logged once and
  /// is tried again at the next change of the avatars or the next connection.
  func reconcile(
    avatars: [Avatar], bindings: [AvatarBinding], reader: any AvatarPackageReading
  ) {
    let bound = Set(bindings.map(\.avatarId))
    for avatar in avatars where bound.contains(avatar.avatarId) {
      guard let hash = avatar.build?.packageHash, avatar.build?.state == Self.ready,
        store.keptHash(for: avatar.avatarId) != hash, running[avatar.avatarId]?.hash != hash
      else { continue }
      let id = avatar.avatarId
      Task {
        do {
          _ = try await self.bring(avatar, reader: reader)
        } catch {
          ClientDiagnostics.reportOnce("avatar_package_not_fetched", key: id + hash, error: error)
        }
      }
    }
  }

  /// Forgets the packages of the avatars that are not in `library`.
  func forget(keeping library: Set<String>) { store.prune(keeping: library) }

  /// Forgets the package of an avatar the engine deleted.
  func forget(_ avatarId: String) { store.remove(avatarId) }

  static let ready = "ready"

  /// Brings the package `avatar` has ready to this device, unless it is kept already, and answers
  /// its hash; nil when the engine has none ready. A fetch already running for the same package is
  /// joined, not started again.
  @discardableResult
  func bring(_ avatar: Avatar, reader: any AvatarPackageReading) async throws -> String? {
    guard let build = avatar.build, build.state == Self.ready, let hash = build.packageHash else {
      return nil
    }
    let id = avatar.avatarId
    if store.keptHash(for: id) == hash { return hash }
    if let current = running[id], current.hash == hash {
      try await current.task.value
      return hash
    }
    let task = Task { [store] in
      let files = try await Self.fetch(avatar: avatar, reader: reader)
      try await Self.keep(files, hash: hash, for: id, in: store)
    }
    running[id] = Running(hash: hash, task: task)
    defer { if running[id]?.hash == hash { running[id] = nil } }
    try await task.value
    onKept?(id)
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
  private static func fetch(avatar: Avatar, reader: any AvatarPackageReading) async throws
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

/// The engine of a client as the source of the bytes of a package.
@MainActor private final class EnginePackageReader: AvatarPackageReading {
  private unowned let client: EngineClient

  init(_ client: EngineClient) { self.client = client }

  func readPackageRange(
    avatarId: String, packageHash: String, path: String, offset: UInt64, length: Int
  ) async throws -> AvatarPackageChunk {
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
