import Foundation
import SoyehtAvatar
import SoyehtProtocol

/// Keeps the face packages the phone sent, one folder each named by the id of its bundle
/// (contract 21 section 8). A bundle is checked before anything is written: its hash is the id it
/// was asked for, its files are within the limits and its paths stay inside the folder. A package
/// is whole or it is not there.
public struct WatchFaceInstaller: Sendable {
  public enum Failure: Error, Equatable, Sendable {
    case tooLarge
    case unreadable
    case wrongHash
    case notABundle
    case noDocument
    case unsafePath
    case invalidPackage
    case notWritten

    public var reason: String {
      switch self {
      case .tooLarge: "The face package is too large for the watch."
      case .unreadable: "The face package could not be read."
      case .wrongHash: "The face package did not match what was asked for."
      case .notABundle: "The face package is damaged."
      case .noDocument: "The face package is missing its description."
      case .unsafePath: "The face package has an invalid file path."
      case .invalidPackage: "The face package could not be loaded."
      case .notWritten: "The face could not be saved on the watch."
      }
    }
  }

  /// The name of the document that makes a folder a package.
  static let document = "avatar.json"

  public let directory: URL
  private let validate: @Sendable (URL) throws -> Void

  public init(
    directory: URL,
    validate: @escaping @Sendable (URL) throws -> Void = { try AvatarPackageFolder.validate($0) }
  ) {
    self.directory = directory
    self.validate = validate
  }

  /// The folder of an installed face, or nil.
  public func folder(of faceId: String) -> URL? {
    let folder = directory.appending(path: faceId, directoryHint: .isDirectory)
    return FileManager.default.fileExists(atPath: folder.appending(path: Self.document).path)
      ? folder : nil
  }

  /// Checks the bundle file at `url` against `faceId` and installs it; returns its folder.
  public func install(bundleAt url: URL, faceId: String) throws -> URL {
    if let held = folder(of: faceId) { return held }
    let bundle: Data
    do {
      let size = try url.resourceValues(forKeys: [.fileSizeKey]).fileSize ?? 0
      guard size <= ClientPolicy.watchFaceBytes else { throw Failure.tooLarge }
      bundle = try Data(contentsOf: url)
    } catch let failure as Failure {
      throw failure
    } catch {
      throw Failure.unreadable
    }
    guard WatchFaceBundle.id(of: bundle) == faceId else { throw Failure.wrongHash }
    let files: [WatchFaceFile]
    do { files = try WatchFaceBundle.unpack(bundle) } catch { throw Failure.notABundle }
    guard files.contains(where: { $0.path == Self.document }) else { throw Failure.noDocument }
    let manager = FileManager.default
    let staging = directory.appending(
      path: ".staging-\(UUID().uuidString)", directoryHint: .isDirectory)
    do {
      try manager.createDirectory(at: staging, withIntermediateDirectories: true)
      let base = staging.standardizedFileURL.path + "/"
      for file in files {
        let target = staging.appending(path: file.path).standardizedFileURL
        // `validPath` already refuses `..` and absolute paths; this is the second check, on the
        // path as the file system will read it.
        guard target.path.hasPrefix(base) else { throw Failure.unsafePath }
        try manager.createDirectory(
          at: target.deletingLastPathComponent(), withIntermediateDirectories: true)
        try file.bytes.write(to: target)
      }
      do { try validate(staging) } catch { throw Failure.invalidPackage }
      let final = directory.appending(path: faceId, directoryHint: .isDirectory)
      // `folder(of:)` already ruled out a valid install, so anything at `final` is incomplete.
      _ = try manager.replaceItemAt(final, withItemAt: staging)
      return final
    } catch let failure as Failure {
      discard(staging)
      throw failure
    } catch {
      discard(staging)
      throw Failure.notWritten
    }
  }

  /// A folder that was not finished is removed; one that cannot be is left for `prune`.
  private func discard(_ staging: URL) {
    do { try FileManager.default.removeItem(at: staging) } catch {
      // Nothing was installed; the next `prune` removes what is left.
    }
  }

  /// Removes every installed face but `kept`, and any staging folder an earlier run left.
  public func prune(keeping kept: Set<String>) {
    let manager = FileManager.default
    let names: [String]
    do { names = try manager.contentsOfDirectory(atPath: directory.path) } catch { return }
    for name in names where !kept.contains(name) {
      do { try manager.removeItem(at: directory.appending(path: name)) } catch {
        // A folder that stays is pruned the next time; it is never read without its id.
      }
    }
  }
}
