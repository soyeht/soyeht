import CoreGraphics
import Foundation
import ImageIO

/// The faces this device can draw in the avatar picker. The engine keeps an avatar's source
/// picture and has no call that sends it back (a ready package is read by the slice that builds
/// them), so a device keeps a small copy of each picture it uploaded itself. An avatar made
/// elsewhere has no face here and the picker draws its initial instead.
public struct AvatarPictureCache: Sendable {
  /// The longest side of a kept copy, in pixels: enough for the picker at any screen density.
  static let longestSide = 256

  public var root: URL

  public init(root: URL = ActiveProfile.dataDirectory.appending(path: "avatar-pictures")) {
    self.root = root
  }

  private func file(for avatarId: String) -> URL {
    root.appending(path: "\(avatarId).png", directoryHint: .notDirectory)
  }

  /// Keeps a small copy of `picture` for `avatarId`. A failure is reported, not fatal: the avatar
  /// exists in the library either way and the picker draws its initial.
  func keep(_ picture: AvatarPicture, for avatarId: String) throws {
    guard let small = AvatarPicture.thumbnail(of: picture.png, longestSide: Self.longestSide)
    else { throw CocoaError(.fileWriteUnknown) }
    try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
    try small.write(to: file(for: avatarId), options: .atomic)
  }

  /// Forgets the face kept for `avatarId`: the avatar is gone.
  func forget(_ avatarId: String) {
    do {
      try FileManager.default.removeItem(at: file(for: avatarId))
    } catch CocoaError.fileNoSuchFile {
      // None was kept: the avatar was made on another device.
    } catch {
      ClientDiagnostics.reportOnce("avatar_face_not_removed", key: avatarId, error: error)
    }
  }

  /// The kept face of `avatarId`, or nil when this device has none.
  public func face(for avatarId: String) -> CGImage? {
    guard let source = CGImageSourceCreateWithURL(file(for: avatarId) as CFURL, nil) else {
      return nil
    }
    return CGImageSourceCreateImageAtIndex(source, 0, nil)
  }
}
