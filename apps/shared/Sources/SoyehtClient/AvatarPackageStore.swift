import Foundation
import SoyehtAvatar

/// A file of a package: its path in the package and its bytes.
struct AvatarPackageFileData: Sendable, Equatable {
  var path: String
  var data: Data
}

/// What can go wrong keeping a package on the device, as a kind and never a path.
enum AvatarPackageStoreError: Error, Equatable {
  /// The avatar's identifier is not a name this device can give a folder.
  case unsafeName
}

/// The packages this device keeps, one folder for each avatar in `faces`' folder, which is where
/// the avatar panes read a face from (`<root>/<avatarId>/avatar.json`). A package is written to a
/// folder of its own beside the others and put in place in one step, so a pane that is reading the
/// folder sees the package before or the package after, never half of either. The hash of the
/// package kept is written beside its files (`package.sha256`: not a picture, so no package has a
/// file of that name), so the next start knows what it has without reading it.
struct AvatarPackageStore: Sendable {
  static let hashFile = "package.sha256"
  private static let incoming = ".incoming-"

  var faces: AvatarFaces

  /// Whether `name` can name a folder of a package: letters, digits, `_` and `-`, and not the
  /// fixture's name.
  static func isFolderName(_ name: String) -> Bool {
    !name.isEmpty && name.utf8.count <= 128 && name != AvatarFaces.fixtureName
      && name.utf8.allSatisfy {
        (0x30...0x39).contains($0) || (0x41...0x5A).contains($0) || (0x61...0x7A).contains($0)
          || $0 == UInt8(ascii: "_") || $0 == UInt8(ascii: "-")
      }
  }

  /// The folder of the avatar's package, or nil when its identifier is no name for one.
  func folder(for avatarId: String) -> URL? {
    Self.isFolderName(avatarId)
      ? faces.root.appending(path: avatarId, directoryHint: .isDirectory) : nil
  }

  /// The hash of the package kept for `avatarId`, or nil when none is kept.
  func keptHash(for avatarId: String) -> String? {
    guard let folder = folder(for: avatarId),
      let data = FileManager.default.contents(
        atPath: folder.appending(path: Self.hashFile).path),
      let text = String(data: data, encoding: .utf8)
    else { return nil }
    let hash = text.trimmingCharacters(in: .whitespacesAndNewlines)
    let present = FileManager.default.fileExists(
      atPath: folder.appending(path: AvatarPackageFetch.document).path)
    return present && hash.utf8.count == 64 ? hash : nil
  }

  /// Keeps `files` as the package `hash` of `avatarId`, replacing the one kept. `files` have been
  /// checked: their paths are the plain ones of the format.
  func install(_ files: [AvatarPackageFileData], hash: String, for avatarId: String) throws {
    guard let target = folder(for: avatarId) else { throw AvatarPackageStoreError.unsafeName }
    let manager = FileManager.default
    try manager.createDirectory(at: faces.root, withIntermediateDirectories: true)
    let staging = faces.root.appending(
      path: Self.incoming + UUID().uuidString, directoryHint: .isDirectory)
    try manager.createDirectory(at: staging, withIntermediateDirectories: false)
    do {
      for file in files {
        let destination = staging.appending(path: file.path, directoryHint: .notDirectory)
        try Self.makeFolders(of: file.path, under: staging)
        try file.data.write(to: destination)
      }
      try Data(hash.utf8).write(to: staging.appending(path: Self.hashFile))
      if manager.fileExists(atPath: target.path) {
        _ = try manager.replaceItemAt(target, withItemAt: staging)
      } else {
        try manager.moveItem(at: staging, to: target)
      }
    } catch {
      removeQuietly(staging)
      throw error
    }
  }

  /// Makes the folders a file's path goes through, one level at a time and never above `staging`,
  /// so a staging folder that is gone is an error and not made again.
  private static func makeFolders(of path: String, under staging: URL) throws {
    var folder = staging
    for name in path.split(separator: "/").dropLast() {
      folder = folder.appending(path: String(name), directoryHint: .isDirectory)
      do {
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: false)
      } catch CocoaError.fileWriteFileExists {
        // The folder is there from an earlier file of the package.
      }
    }
  }

  /// Removes the package kept for `avatarId`, returning whether one was there.
  @discardableResult
  func remove(_ avatarId: String) -> Bool {
    guard let folder = folder(for: avatarId),
      FileManager.default.fileExists(atPath: folder.path)
    else { return false }
    removeQuietly(folder)
    return true
  }

  /// Removes the folders of installs that did not finish. Only for a time when none is under way.
  func removeLeftovers() {
    for name in listing() where name.hasPrefix(Self.incoming) {
      removeQuietly(faces.root.appending(path: name))
    }
  }

  /// Removes the packages of the avatars that are not in `kept`, returning their identifiers. The
  /// fixture is the device's own and stays.
  @discardableResult
  func prune(keeping kept: Set<String>) -> [String] {
    var removed: [String] = []
    for name in listing() where Self.isFolderName(name) && !kept.contains(name) {
      removeQuietly(faces.root.appending(path: name))
      removed.append(name)
    }
    return removed
  }

  private func listing() -> [String] {
    guard FileManager.default.fileExists(atPath: faces.root.path) else { return [] }
    do {
      return try FileManager.default.contentsOfDirectory(atPath: faces.root.path)
    } catch {
      ClientDiagnostics.reportOnce("avatar_packages_not_listed", key: "root", error: error)
      return []
    }
  }

  /// A removal that fails leaves a folder the next prune or start removes: it is no error of the caller's.
  private func removeQuietly(_ url: URL) {
    do {
      try FileManager.default.removeItem(at: url)
    } catch {
      ClientDiagnostics.reportOnce(
        "avatar_package_not_removed", key: url.lastPathComponent, error: error)
    }
  }
}
