import Foundation
import SoyehtProtocol
import SoyehtWatchRelay

/// The face packages of the phone as bundles ready to transfer (contract 21 section 8). A bundle
/// is made again only when the files of its folder changed, it is made off the main thread, and a
/// bundle no avatar of the list has any more is deleted.
actor WatchFaceLibrary {
  struct Entry: Equatable, Sendable {
    let avatarId: String
    let faceId: String
    let bytes: Int
    let url: URL
    let signature: String
  }

  private var entries: [String: Entry] = [:]
  private let directory: URL

  init(
    directory: URL = FileManager.default.temporaryDirectory
      .appending(path: "soyeht-watch-faces", directoryHint: .isDirectory)
  ) {
    self.directory = directory
  }

  /// The bundle of the package in `folder`, or nil when the folder is not one the relay may send
  /// (a link, too many files or bytes, a path the bundle refuses, a file that cannot be read).
  func entry(avatarId: String, folder: URL) -> Entry? {
    guard let found = Self.files(in: folder) else {
      entries[avatarId] = nil
      return nil
    }
    let signature = found.map { "\($0.path):\($0.size):\($0.modified)" }.joined(separator: "|")
    if let held = entries[avatarId], held.signature == signature,
      Self.hasBundle(at: held.url, bytes: held.bytes)
    {
      return held
    }
    do {
      let bundle = try WatchFaceBundle.pack(
        try found.map { WatchFaceFile(path: $0.path, bytes: try Data(contentsOf: $0.url)) })
      let faceId = WatchFaceBundle.id(of: bundle)
      try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
      let url = directory.appending(path: faceId + ".bundle")
      if !Self.hasBundle(at: url, bytes: bundle.count) {
        try bundle.write(to: url, options: .atomic)
      }
      let made = Entry(
        avatarId: avatarId, faceId: faceId, bytes: bundle.count, url: url, signature: signature)
      entries[avatarId] = made
      return made
    } catch {
      WatchLog.failure("watch_face_bundle_failed", error)
      entries[avatarId] = nil
      return nil
    }
  }

  /// The bundle with this id, when the library made it and its file is still intact.
  func entry(faceId: String) -> Entry? {
    entries.values.first { $0.faceId == faceId && Self.hasBundle(at: $0.url, bytes: $0.bytes) }
  }

  /// Whether the bundle file is still on disk with the size it was built at.
  private static func hasBundle(at url: URL, bytes: Int) -> Bool {
    let attrs: [FileAttributeKey: Any]
    do { attrs = try FileManager.default.attributesOfItem(atPath: url.path) } catch {
      return false
    }
    return attrs[.type] as? FileAttributeType == .typeRegular
      && (attrs[.size] as? NSNumber)?.intValue == bytes
  }

  /// Keeps the bundles of these avatars and deletes every other, in the library and on disk.
  func keep(avatars: Set<String>) {
    entries = entries.filter { avatars.contains($0.key) }
    let kept = Set(entries.values.map { $0.url.lastPathComponent })
    let names: [String]
    do { names = try FileManager.default.contentsOfDirectory(atPath: directory.path) } catch {
      return  // no folder yet: nothing was made
    }
    for name in names where !kept.contains(name) {
      do { try FileManager.default.removeItem(at: directory.appending(path: name)) } catch {
        WatchLog.failure("watch_face_prune_failed", error)
      }
    }
  }

  private struct Found {
    let path: String
    let url: URL
    let size: Int
    let modified: Double
  }

  /// The regular files of the folder, by path; nil when it holds a link, or too much.
  private static func files(in folder: URL) -> [Found]? {
    let base = folder.resolvingSymlinksInPath()
    let keys: [URLResourceKey] = [
      .isRegularFileKey, .isSymbolicLinkKey, .fileSizeKey, .contentModificationDateKey,
    ]
    guard
      let walk = FileManager.default.enumerator(
        at: base, includingPropertiesForKeys: keys, options: [.skipsHiddenFiles])
    else { return nil }
    var found: [Found] = []
    var total = 0
    for case let url as URL in walk {
      let values: URLResourceValues
      do { values = try url.resourceValues(forKeys: Set(keys)) } catch {
        // A file that cannot be read is a package that cannot be sent; the folder is not offered.
        return nil
      }
      if values.isSymbolicLink == true { return nil }
      guard values.isRegularFile == true else { continue }
      let size = values.fileSize ?? 0
      total += size
      guard found.count < ClientPolicy.watchFaceFilesMax, total <= ClientPolicy.watchFaceBytes
      else { return nil }
      let relative = url.resolvingSymlinksInPath().pathComponents
        .dropFirst(base.pathComponents.count).joined(separator: "/")
      found.append(
        Found(
          path: relative, url: url, size: size,
          modified: values.contentModificationDate?.timeIntervalSince1970 ?? 0))
    }
    return found.sorted { $0.path < $1.path }
  }
}
