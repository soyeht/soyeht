import AudioCommon
import Foundation
import SoyehtClient

/// Where the downloader keeps one model on disk, worked out without touching the disk.
///
/// The downloader's own `getCacheDirectory` creates the folder it returns, so asking it whether
/// a model is installed would leave an empty folder behind for a person who never pressed
/// Install. This type mirrors its layout instead, and a test compares the two. Asking creates
/// nothing: folders are made only once the person has agreed to the download, by
/// `keepOutOfBackups` and then the downloader.
struct ModelCacheLocation: Sendable {
  let modelId: String
  /// The folder the models are kept in. On a Mac it is `speech-models` in the app's data folder,
  /// so deleting the data deletes them; on a phone or tablet it is `qwen3-speech` in the caches of
  /// the app's container, which goes with the app.
  let base: URL
  /// Where an earlier build kept the models, when that is not `base`: the downloader's shared
  /// cache on a Mac. It is read only to find a copy this app marked, and nothing in it is deleted
  /// unless the person asks.
  let older: URL?

  private let exclude: @Sendable (URL) throws -> Void

  /// The model where the app keeps it.
  init(modelId: String) {
    self.init(modelId: modelId, base: Self.defaultBase(), older: Self.olderBase())
  }

  init(
    modelId: String, base: URL, older: URL? = nil,
    exclude: @escaping @Sendable (URL) throws -> Void = Self.excludeFromBackups
  ) {
    self.modelId = modelId
    self.base = base
    self.older = older
    self.exclude = exclude
  }

  /// The older flat layout, `aufklarer_Model`, which the downloader keeps using while it still
  /// holds the weights.
  private var flat: URL {
    base.appendingPathComponent(HuggingFaceDownloader.sanitizedCacheKey(for: modelId))
  }

  /// The Hub layout, `models/aufklarer/Model`.
  private var hub: URL {
    base.appendingPathComponent("models", isDirectory: true)
      .appendingPathComponent(modelId, isDirectory: true)
  }

  /// The folder the downloader reads and writes. It may not exist yet.
  var directory: URL {
    HuggingFaceDownloader.weightsExist(in: flat) ? flat : hub
  }

  /// Written into the folder after a complete download and load, so a download that was cut
  /// short does not count as installed.
  private static let installedMarker = ".soyeht-installed"

  var isInstalled: Bool {
    FileManager.default.fileExists(
      atPath: directory.appendingPathComponent(Self.installedMarker).path)
  }

  /// Whether any entry exists in this model's folder (not an empty folder). Creates nothing.
  var hasFiles: Bool {
    [flat, hub].contains { folder in
      FileManager.default.enumerator(
        at: folder, includingPropertiesForKeys: nil, options: .skipsSubdirectoryDescendants
      )?.nextObject() != nil
    }
  }

  /// Records that the model in `directory` was downloaded and loaded completely.
  func markInstalled() throws {
    try Data().write(to: directory.appendingPathComponent(Self.installedMarker))
  }

  /// Makes the folder of the models and keeps it out of backups: they can be downloaded again.
  /// Called once the person has agreed to a download and before it starts, so that one cut short
  /// is left out too. A folder that cannot be excluded is logged and still downloaded into.
  func keepOutOfBackups() {
    ClientDiagnostics.attempt("dictation_models_stay_in_backups", key: base.path) {
      try exclude(base)
    }
  }

  private static let excludeFromBackups: @Sendable (URL) throws -> Void = { base in
    try FileManager.default.createDirectory(at: base, withIntermediateDirectories: true)
    var folder = base
    var values = URLResourceValues()
    values.isExcludedFromBackup = true
    try folder.setResourceValues(values)
  }

  /// Deletes every folder this model could live in, then the empty folders the downloader made
  /// around it, so the cache root is gone too when no other model uses it. Does nothing for a
  /// model that was never downloaded.
  func removeAll(fileManager: FileManager = .default) throws {
    for folder in [flat, hub] where fileManager.fileExists(atPath: folder.path) {
      try fileManager.removeItem(at: folder)
    }
    removeEmptyFolders()
  }

  /// Removes `models/<organisation>`, `models` and the cache root itself, each only while it is
  /// empty: `rmdir` refuses a folder that holds anything, so nothing else can go with one.
  private func removeEmptyFolders() {
    var parent = hub.deletingLastPathComponent()
    // A folder that is not there (a flat copy has no `models`) does not end the walk.
    while parent.path.hasPrefix(base.path), rmdir(parent.path) == 0 || errno == ENOENT {
      parent.deleteLastPathComponent()
    }
  }

  /// This model's folders in `older` that carry this app's marker. A folder without it may be
  /// another application's, and is never counted or removed.
  private var olderCopies: [URL] {
    guard let older else { return [] }
    let earlier = ModelCacheLocation(modelId: modelId, base: older)
    return [earlier.flat, earlier.hub].filter {
      FileManager.default.fileExists(atPath: $0.appendingPathComponent(Self.installedMarker).path)
    }
  }

  /// What an earlier build left and where, or nil when it left nothing.
  func olderCopy() -> OlderModelCopy.Found? {
    let copies = olderCopies
    guard !copies.isEmpty else { return nil }
    return OlderModelCopy.Found(
      bytes: copies.reduce(0) { $0 + Self.bytes(in: $1) },
      folder: copies.map { ($0.path as NSString).abbreviatingWithTildeInPath }
        .joined(separator: ", "))
  }

  /// Deletes what an earlier build left, and the folders around it that this leaves empty.
  func removeOlderCopy() throws {
    guard let older else { return }
    let copies = olderCopies
    guard !copies.isEmpty else { return }
    for copy in copies {
      try FileManager.default.removeItem(at: copy)
    }
    ModelCacheLocation(modelId: modelId, base: older).removeEmptyFolders()
  }

  private static func bytes(in folder: URL) -> Int64 {
    let files = FileManager.default.enumerator(
      at: folder, includingPropertiesForKeys: [.fileSizeKey])
    var total: Int64 = 0
    while let file = files?.nextObject() as? URL {
      // A file that cannot be asked about is left out of the size shown.
      total += Int64((try? file.resourceValues(forKeys: [.fileSizeKey]))?.fileSize ?? 0)
    }
    return total
  }

  /// Where the models are kept when the caller names no folder. The downloader's own default, a
  /// cache folder that is not named after this app and that another app may share, is not used:
  /// no model is loaded from it or moved out of it.
  static func defaultBase() -> URL {
    #if os(macOS)
      return ActiveProfile.dataDirectory.appending(
        path: "speech-models", directoryHint: .isDirectory)
    #else
      let root =
        FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first
        ?? FileManager.default.temporaryDirectory
      return root.appendingPathComponent("qwen3-speech", isDirectory: true)
    #endif
  }

  /// The folder an earlier build of the Mac app kept the models in. A phone's is still `base`.
  static func olderBase() -> URL? {
    #if os(macOS)
      return FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first?
        .appendingPathComponent("qwen3-speech", isDirectory: true)
    #else
      return nil
    #endif
  }
}
