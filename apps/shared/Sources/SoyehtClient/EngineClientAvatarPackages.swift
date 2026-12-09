import Foundation
import SoyehtAvatar
import SoyehtProtocol

/// What a relay of the avatar to another device asks of this one: where the package of an avatar is,
/// brought up to date first. The phone carries the avatar to the watch with the package it holds
/// (contract 19 section 8, contract 21 section 8). `EngineClient` is the provider; a test of a relay
/// passes its own.
@MainActor public protocol AvatarPackageProviding: AnyObject {
  /// The folder of the package of `avatarId` that this device holds after asking the engine for a
  /// newer one: the one the engine has ready now, or, when the engine cannot be asked or cannot
  /// send it, the one this device held before. Nil when the avatar has no package anywhere this
  /// device can reach. The folder is the avatar panes' (`AvatarFaces`), `avatar.json` and the
  /// pictures it lists, kept whole.
  func currentAvatarPackageFolder(_ avatarId: String) async throws -> URL?
}

extension EngineClient: AvatarPackageReading, AvatarPackageProviding {
  func readPackageRange(
    avatarId: String, packageHash: String, path: String, offset: UInt64, length: Int
  ) async throws -> AvatarPackageChunk {
    let response = try await requestResponse(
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

  public func currentAvatarPackageFolder(_ avatarId: String) async throws -> URL? {
    if let avatar = avatars.avatar(avatarId) {
      do {
        try await avatarPackages.bring(avatar, reader: self)
      } catch {
        // The engine cannot be asked or cannot send it: what the device held still draws the face.
        if avatarPackages.keptFolder(for: avatarId) == nil { throw error }
      }
    }
    return avatarPackages.keptFolder(for: avatarId)
  }

  /// Brings what the device keeps of the avatars up to date after the avatars changed. `listed`
  /// says the whole library has been read (a connection began), which is when the packages of
  /// avatars that are gone are forgotten: an event read before the library is not the library.
  func settleAvatars(listed: Bool) {
    avatarPanes.settle(in: self)
    guard engineOffers(.avatars) else { return }
    avatarPackages.onKept = { [weak self] avatarId in self?.avatarPanes.packageKept(for: avatarId) }
    if listed { avatarPackages.forget(keeping: Set(avatars.avatars.map(\.avatarId))) }
    avatarPackages.reconcile(
      avatars: avatars.avatars, bindings: Array(avatars.bindings.values), reader: self)
  }
}
