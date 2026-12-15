import Foundation

/// How a saved machine is reached, and what that route needs (contract 22, section 1). A paired
/// machine's credential is kept apart, under the machine's id.
public enum SavedRoute: Codable, Sendable, Equatable {
  case ssh(SSHTarget)
  case paired
}

/// The client's own record of a remote machine. Its `id` is made by the client when the person
/// adds the machine, and it is the key of everything kept for the machine; `engineId` is what the
/// engine answered with the first time, and what every later connection is checked against.
public struct SavedMachine: Codable, Sendable, Equatable, Identifiable {
  public let id: String
  public var name: String
  public let route: SavedRoute
  public var engineId: String?
}

/// Where the saved machines are kept between runs. Nothing else of a remote machine is: after the
/// app starts again it shows each machine by its name, with no workspaces (contract 22, section 2).
public protocol MachineStore: Sendable {
  func load() throws -> [SavedMachine]
  func save(_ machines: [SavedMachine]) throws
}

/// The machines as a file in the app's own data directory.
public struct FileMachineStore: MachineStore {
  private let url: URL

  public init(url: URL) { self.url = url }

  public func load() throws -> [SavedMachine] {
    guard FileManager.default.fileExists(atPath: url.path) else { return [] }
    return try JSONDecoder().decode([SavedMachine].self, from: Data(contentsOf: url))
  }

  /// The file lists every `user@host:port` and engine id of the person's machines, so it is
  /// readable by this account alone: the folder is made owner-only when it is made here, and the
  /// file is created with mode 0600 (`open` with `O_EXCL`, so no other mode ever holds its bytes)
  /// under another name and moved into place.
  public func save(_ machines: [SavedMachine]) throws {
    let manager = FileManager.default
    let folder = url.deletingLastPathComponent()
    try manager.createDirectory(
      at: folder, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
    let partial = folder.appending(path: ".\(url.lastPathComponent).\(UUID().uuidString).partial")
    let descriptor = open(partial.path, O_WRONLY | O_CREAT | O_EXCL, 0o600)
    guard descriptor >= 0 else { throw POSIXError(POSIXErrorCode(rawValue: errno) ?? .EIO) }
    let file = FileHandle(fileDescriptor: descriptor, closeOnDealloc: true)
    do {
      try file.write(contentsOf: JSONEncoder().encode(machines))
      try file.close()
      _ = try manager.replaceItemAt(url, withItemAt: partial)
    } catch {
      // ignored: the write's own error is the one thrown; the partial file is of no use
      try? manager.removeItem(at: partial)
      throw error
    }
  }
}
