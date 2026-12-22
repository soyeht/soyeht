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

  private let exclude: @Sendable (URL) throws -> Void

  init(
    modelId: String, base: URL = Self.defaultBase(),
    exclude: @escaping @Sendable (URL) throws -> Void = Self.excludeFromBackups
  ) {
    self.modelId = modelId
    self.base = base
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
    var parent = hub.deletingLastPathComponent()
    while parent.path.hasPrefix(base.path), Self.isEmptyDirectory(parent, fileManager) {
      try fileManager.removeItem(at: parent)
      parent.deleteLastPathComponent()
    }
  }

  private static func isEmptyDirectory(_ url: URL, _ fileManager: FileManager) -> Bool {
    // A folder that cannot be listed is kept: the cleanup only removes what it can see is empty.
    (try? fileManager.contentsOfDirectory(atPath: url.path))?.isEmpty == true
  }

  /// Where the models are kept when the caller names no folder. The downloader's own default, a
  /// cache folder that is not named after this app and that another app may share, is not used:
  /// nothing is read from it, moved out of it or deleted in it.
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
}
