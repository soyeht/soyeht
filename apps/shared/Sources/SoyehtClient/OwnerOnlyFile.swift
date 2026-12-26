import Foundation

/// Writes `data` to `url` readable by this account alone (mode 0600, created under a partial name
/// with `O_EXCL` and moved into place). When `createDirectory` is false, a missing parent folder
/// fails instead of being created.
func writeOwnerOnly(_ data: Data, to url: URL, createDirectory: Bool) throws {
  let manager = FileManager.default
  let folder = url.deletingLastPathComponent()
  if createDirectory {
    try manager.createDirectory(
      at: folder, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
  }
  let partial = folder.appending(path: ".\(url.lastPathComponent).\(UUID().uuidString).partial")
  let descriptor = open(partial.path, O_WRONLY | O_CREAT | O_EXCL, 0o600)
  guard descriptor >= 0 else { throw POSIXError(POSIXErrorCode(rawValue: errno) ?? .EIO) }
  let file = FileHandle(fileDescriptor: descriptor, closeOnDealloc: true)
  do {
    try file.write(contentsOf: data)
    try file.close()
    _ = try manager.replaceItemAt(url, withItemAt: partial)
  } catch {
    // ignored: the write's own error is the one thrown; the partial file is of no use
    try? manager.removeItem(at: partial)
    throw error
  }
}
