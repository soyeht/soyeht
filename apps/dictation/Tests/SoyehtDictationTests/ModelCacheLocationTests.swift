import AudioCommon
import Foundation
import SoyehtClient
import Testing
import os

@testable import SoyehtDictation

private let modelId = "aufklarer/Test-Model"

/// Runs `body` with a fresh temporary folder and a cache location inside it, so no test touches
/// the real caches. The folder is deleted afterwards.
private func inScratchCache(
  _ body: (_ root: URL, _ location: ModelCacheLocation) throws -> Void
) throws {
  let root = FileManager.default.temporaryDirectory
    .appendingPathComponent("model-cache-\(UUID().uuidString)", isDirectory: true)
  try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
  defer { try? FileManager.default.removeItem(at: root) }
  let base = root.appendingPathComponent("speech-models", isDirectory: true)
  try body(root, ModelCacheLocation(modelId: modelId, base: base))
}

private func exists(_ url: URL) -> Bool { FileManager.default.fileExists(atPath: url.path) }

private func isEmpty(_ folder: URL) throws -> Bool {
  try FileManager.default.contentsOfDirectory(atPath: folder.path).isEmpty
}

private func make(_ url: URL) throws {
  try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
}

#if os(macOS)
  @Test func onAMacTheModelsAreInTheAppsDataAndNotInTheSharedCache() {
    let base = ModelCacheLocation.defaultBase()
    #expect(base.path.hasPrefix(ActiveProfile.dataDirectory.path + "/"))
    #expect(!base.path.contains("Library/Caches"))
    #expect(!base.path.contains("qwen3-speech"))
  }
#endif

@Test func askingWhereTheModelLivesCreatesNothingOnDisk() throws {
  try inScratchCache { root, location in
    #expect(!NemotronModelHolder(location: location).isInstalled)
    #expect(!KokoroModelHolder(location: location).isInstalled)
    #expect(!location.hasFiles)
    let empty = try isEmpty(root)
    #expect(empty)
  }
}

@Test func hasFilesIsFalseForEmptyFolderAndTrueOnceAnEntryExists() throws {
  try inScratchCache { _, location in
    try make(location.directory)
    #expect(!location.hasFiles)
    try Data([1]).write(to: location.directory.appendingPathComponent("part"))
    #expect(location.hasFiles)
  }
}

@Test func theFolderIsTheOneTheDownloaderUses() throws {
  try inScratchCache { _, location in
    let downloaders = try HuggingFaceDownloader.getCacheDirectory(
      for: modelId, basePath: location.base)
    #expect(location.directory.standardizedFileURL == downloaders.standardizedFileURL)
  }
}

@Test func aModelAlreadyInTheOlderFlatFolderIsFoundThere() throws {
  try inScratchCache { _, location in
    let flat = location.base.appendingPathComponent(
      HuggingFaceDownloader.sanitizedCacheKey(for: modelId))
    try make(flat.appendingPathComponent("encoder.mlmodelc"))

    let downloaders = try HuggingFaceDownloader.getCacheDirectory(
      for: modelId, basePath: location.base)
    #expect(location.directory.standardizedFileURL == flat.standardizedFileURL)
    #expect(location.directory.standardizedFileURL == downloaders.standardizedFileURL)
  }
}

@Test func removingAnInstalledModelDeletesItsFolderAndTheEmptyOnesAroundIt() throws {
  try inScratchCache { root, location in
    let holder = NemotronModelHolder(location: location)
    try make(location.directory.appendingPathComponent("encoder.mlmodelc"))
    try Data().write(to: location.directory.appendingPathComponent(".soyeht-installed"))
    #expect(holder.isInstalled)

    try holder.remove()

    #expect(!holder.isInstalled)
    #expect(!exists(location.directory))
    #expect(!exists(location.base))
    #expect(exists(root))
  }
}

@Test func removingKeepsAFolderAnotherModelStillUses() throws {
  try inScratchCache { _, location in
    let other = location.base.appendingPathComponent("models/aufklarer/Other-Model")
    try make(other)
    try make(location.directory)

    try location.removeAll()

    #expect(!exists(location.directory))
    #expect(exists(other))
  }
}

@Test func removingAModelThatWasNeverDownloadedDoesNothing() throws {
  try inScratchCache { root, location in
    try NemotronModelHolder(location: location).remove()
    let empty = try isEmpty(root)
    #expect(empty)
  }
}

@Test func aModelCountsAsInstalledOnlyAfterItIsMarkedAndThenNeverBefore() throws {
  try inScratchCache { _, location in
    #expect(!location.isInstalled)
    try make(location.directory)
    // Files on disk are not enough: a download that was cut short has them too.
    #expect(!location.isInstalled)
    try location.markInstalled()
    #expect(location.isInstalled)
    #expect(NemotronModelHolder(location: location).isInstalled)
    #expect(KokoroModelHolder(location: location).isInstalled)
    try location.removeAll()
    #expect(!location.isInstalled)
  }
}

@Test func onlyAMarkedCopyInTheOlderFolderIsCountedAndRemoved() throws {
  try inScratchCache { root, location in
    let older = root.appendingPathComponent("qwen3-speech", isDirectory: true)
    let now = ModelCacheLocation(modelId: modelId, base: location.base, older: older)
    let theirs = ModelCacheLocation(modelId: modelId, base: older).directory
    let another = older.appendingPathComponent("models/aufklarer/Other-Model")
    try make(another)
    try make(theirs)
    try Data(count: 7).write(to: theirs.appendingPathComponent("weights"))
    // Without the marker it may be another application's.
    #expect(now.olderCopy() == nil)
    try now.removeOlderCopy()
    #expect(exists(theirs.appendingPathComponent("weights")))

    try Data().write(to: theirs.appendingPathComponent(".soyeht-installed"))
    #expect(now.olderCopy()?.bytes == 7)
    #expect(now.olderCopy()?.folder == (theirs.path as NSString).abbreviatingWithTildeInPath)
    #expect(!now.isInstalled, "nothing loads from the older folder")
    try now.removeOlderCopy()
    #expect(!exists(theirs))
    #expect(exists(another), "a folder that holds another model stays, with its parents")
    #expect(now.olderCopy() == nil)

    // With nothing else in them, the folders around the copy go too, the cache root included.
    try FileManager.default.removeItem(at: another)
    try make(theirs)
    try Data().write(to: theirs.appendingPathComponent(".soyeht-installed"))
    let loose = older.appendingPathComponent("models/loose")
    try Data().write(to: loose)
    try now.removeOlderCopy()
    #expect(!exists(theirs.deletingLastPathComponent()))
    #expect(exists(loose), "a parent that holds any other file stays")
    try FileManager.default.removeItem(at: loose)
    try make(theirs)
    try Data().write(to: theirs.appendingPathComponent(".soyeht-installed"))
    try now.removeOlderCopy()
    #expect(!exists(older))
    #expect(exists(root))

    // A copy in the flat layout has no `models` folder above it, and leaves no cache root either.
    let flat = older.appendingPathComponent(HuggingFaceDownloader.sanitizedCacheKey(for: modelId))
    try make(flat.appendingPathComponent("encoder.mlmodelc"))
    try Data().write(to: flat.appendingPathComponent(".soyeht-installed"))
    try now.removeOlderCopy()
    #expect(!exists(older))
  }
}

#if os(macOS)
  @Test func theOlderFolderIsTheSharedCacheAndOnlyForTheAppsOwnLocation() {
    #expect(ModelCacheLocation(modelId: modelId).older?.lastPathComponent == "qwen3-speech")
    #expect(ModelCacheLocation(modelId: modelId, base: URL(fileURLWithPath: "/tmp/b")).older == nil)
  }
#endif

/// Whether the system was told to leave `folder` out of backups, asked anew from the disk.
private func isLeftOutOfBackups(_ folder: URL) throws -> Bool {
  let fresh = URL(fileURLWithPath: folder.path, isDirectory: true)
  return try fresh.resourceValues(forKeys: [.isExcludedFromBackupKey]).isExcludedFromBackup == true
}

/// What the loader of a test saw each time it ran.
private final class Loads: Sendable {
  let seen = OSAllocatedUnfairLock<[(installed: Bool, excluded: Bool)]>(initialState: [])
}

/// A holder whose model is a string: its loader notes what it found, writes a file as a download
/// would, and fails when `cutShort`.
private func holder(
  _ location: ModelCacheLocation, _ loads: Loads, cutShort: Bool = false
) -> LocalModelHolder<String> {
  LocalModelHolder(location: location) { installed, directory, _ in
    let excluded = (try? isLeftOutOfBackups(location.base)) == true
    loads.seen.withLock { $0.append((installed, excluded)) }
    try make(directory)
    try Data().write(to: directory.appendingPathComponent("weights"))
    if cutShort { throw CocoaError(.fileWriteOutOfSpace) }
    return "model"
  }
}

@Test func anInstallLeavesTheModelsOutOfBackupsBeforeTheDownloadStarts() async throws {
  let root = FileManager.default.temporaryDirectory
    .appendingPathComponent("model-backups-\(UUID().uuidString)", isDirectory: true)
  defer { try? FileManager.default.removeItem(at: root) }
  let other = root.appendingPathComponent("other", isDirectory: true)
  try make(other)
  // A folder nothing was said about reads as backed up, so the flag below is the holder's doing.
  #expect(try !isLeftOutOfBackups(other))
  let location = ModelCacheLocation(
    modelId: modelId, base: root.appendingPathComponent("speech-models", isDirectory: true))
  let loads = Loads()
  let model = holder(location, loads)

  try await model.install { _ in }

  #expect(model.isInstalled)
  #expect(model.current == "model")
  #expect(try isLeftOutOfBackups(location.base))
  // The next run of the app takes the installed branch: nothing is fetched.
  try await holder(location, loads).install { _ in }
  let seen = loads.seen.withLock { $0 }
  #expect(seen.map(\.installed) == [false, true])
  #expect(seen.map(\.excluded) == [true, true])
}

@Test func aDownloadCutShortIsNotInstalledAndStaysOutOfBackups() async throws {
  let root = FileManager.default.temporaryDirectory
    .appendingPathComponent("model-cut-\(UUID().uuidString)", isDirectory: true)
  defer { try? FileManager.default.removeItem(at: root) }
  let location = ModelCacheLocation(
    modelId: modelId, base: root.appendingPathComponent("speech-models", isDirectory: true))
  let model = holder(location, Loads(), cutShort: true)

  await #expect(throws: CocoaError.self) { try await model.install { _ in } }

  #expect(!model.isInstalled)
  #expect(model.current == nil)
  #expect(exists(location.directory.appendingPathComponent("weights")))
  #expect(try isLeftOutOfBackups(location.base))
}

@Test func aFolderThatCannotBeLeftOutOfBackupsDoesNotFailTheInstall() async throws {
  let root = FileManager.default.temporaryDirectory
    .appendingPathComponent("model-kept-\(UUID().uuidString)", isDirectory: true)
  defer { try? FileManager.default.removeItem(at: root) }
  let location = ModelCacheLocation(
    modelId: modelId, base: root.appendingPathComponent("speech-models", isDirectory: true),
    exclude: { _ in throw CocoaError(.fileWriteNoPermission) })
  let model = holder(location, Loads())

  try await model.install { _ in }

  #expect(model.isInstalled)
  #expect(model.current == "model")
}
