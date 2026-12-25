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
  /// readable by this account alone.
  public func save(_ machines: [SavedMachine]) throws {
    try writeOwnerOnly(JSONEncoder().encode(machines), to: url, createDirectory: true)
  }
}
