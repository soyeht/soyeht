import Foundation
import Testing

@testable import SoyehtClient
@testable import SoyehtWatchRelay

private let faceFiles = ["avatar.json": Data("{}".utf8), "base.png": Data([1, 2, 3])]

private func withFaceFolder(_ body: (URL) async throws -> Void) async throws {
  let folder = FileManager.default.temporaryDirectory
    .appending(path: "face-files-\(UUID().uuidString)", directoryHint: .isDirectory)
    .resolvingSymlinksInPath()
  try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
  defer { try? FileManager.default.removeItem(at: folder) }
  try await body(folder)
}

@Test func anIncompleteFolderOfAFaceIsReplaced() async throws {
  try await withFaceFolder { root in
    let packed = try WatchFaceBundle.pack(
      faceFiles.sorted { $0.key < $1.key }.map { WatchFaceFile(path: $0.key, bytes: $0.value) })
    let (id, file) = (WatchFaceBundle.id(of: packed), root.appending(path: "sent"))
    try packed.write(to: file)
    let installer = WatchFaceInstaller(
      directory: root.appending(path: "faces"), validate: { _ in })
    let broken = root.appending(path: "faces/\(id)")
    try FileManager.default.createDirectory(at: broken, withIntermediateDirectories: true)
    try Data([9]).write(to: broken.appending(path: "left.png"))

    let folder = try installer.install(bundleAt: file, faceId: id)
    #expect(try Data(contentsOf: folder.appending(path: "base.png")) == faceFiles["base.png"])
    #expect(!FileManager.default.fileExists(atPath: folder.appending(path: "left.png").path))
  }
}

@Test func aBundleThatWasRemovedOrCutIsMadeAgain() async throws {
  try await withFaceFolder { root in
    let package = root.appending(path: "package")
    try FileManager.default.createDirectory(at: package, withIntermediateDirectories: true)
    for (name, bytes) in faceFiles { try bytes.write(to: package.appending(path: name)) }
    let library = WatchFaceLibrary(directory: root.appending(path: "bundles"))
    let made = try #require(await library.entry(avatarId: "a", folder: package))
    let whole = try Data(contentsOf: made.url)

    try FileManager.default.removeItem(at: made.url)
    #expect(await library.entry(faceId: made.faceId) == nil)
    #expect(await library.entry(avatarId: "a", folder: package) == made)
    #expect(try Data(contentsOf: made.url) == whole)

    try whole.prefix(4).write(to: made.url)
    #expect(await library.entry(avatarId: "a", folder: package) == made)
    #expect(try Data(contentsOf: made.url) == whole)
  }
}
