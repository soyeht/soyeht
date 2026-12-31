import CoreGraphics
import Foundation
import Observation
import SoyehtProtocol
import SoyehtWatchRelay

/// A picture on its way into the library: chosen from a file or the photos, shown, named, and then
/// added with `avatar.create`. The avatar screen has one of these for "Upload a picture"; the
/// screen that builds a face from a catalogue's image model (a later slice) is another way into
/// the same library and sits beside it.
@MainActor @Observable public final class AvatarPictureIntake {
  /// The picture chosen and not yet added.
  public private(set) var picture: AvatarPicture?
  /// The chosen picture drawn small.
  public private(set) var face: CGImage?
  /// What the person calls the avatar; the file's name until they type their own.
  public var name = ""
  /// What went wrong the last time, in words for the person.
  public private(set) var failure: String?
  /// A picture is being read or added.
  public private(set) var isWorking = false

  @ObservationIgnored private let client: EngineClient
  @ObservationIgnored private let cache: AvatarPictureCache
  /// The idempotency key of the current `(name, picture)` attempt, reused on retry.
  @ObservationIgnored private var pendingAttempt:
    (name: String, picture: AvatarPicture, key: String)?

  public init(client: EngineClient, cache: AvatarPictureCache = AvatarPictureCache()) {
    self.client = client
    self.cache = cache
  }

  /// The name as the engine will keep it: no blanks around it, and within the limit.
  var trimmedName: String { name.trimmingCharacters(in: .whitespacesAndNewlines) }

  /// Why the picture cannot be added, or nil when it can.
  public var blocker: String? {
    if picture == nil { return "Choose a picture of a face." }
    if trimmedName.isEmpty { return "Give the avatar a name." }
    if WatchText.length(trimmedName) > ProtocolLimits.avatarNameChars {
      return "A name takes at most \(ProtocolLimits.avatarNameChars) characters."
    }
    if client.avatars.avatars.count >= ProtocolLimits.avatarCount {
      return "The library holds \(ProtocolLimits.avatarCount) avatars, which is the most."
    }
    return nil
  }

  public var canAdd: Bool { blocker == nil && !isWorking }

  /// Reads the picture in `data`. `suggestedName` becomes the name when none is typed yet.
  public func choose(data: Data, suggestedName: String = "") async {
    await choose {
      try AvatarPicture.prepare(from: data)
    } suggestedName: {
      suggestedName
    }
  }

  /// Handles a file picker result: reads the chosen URL or records the import failure.
  func choose(_ result: Result<URL, any Error>) async {
    switch result {
    case .success(let url): await choose(contentsOf: url)
    case .failure: fail("That file could not be read.")
    }
  }

  /// Handles photo picker data: reads it or records that the photo could not be read.
  func choose(photo data: Data?) async {
    guard let data else {
      fail("That photo could not be read.")
      return
    }
    await choose(data: data)
  }

  /// Reads the picture in the file at `url`, a file the person picked.
  public func choose(contentsOf url: URL) async {
    guard !isWorking else { return }
    let scoped = url.startAccessingSecurityScopedResource()
    defer { if scoped { url.stopAccessingSecurityScopedResource() } }
    await choose {
      let size = try url.resourceValues(forKeys: [.fileSizeKey]).fileSize ?? 0
      guard size <= AvatarPicture.maxFileBytes else { throw AvatarPictureFailure.fileTooLarge }
      return try AvatarPicture.prepare(from: try Data(contentsOf: url))
    } suggestedName: {
      url.deletingPathExtension().lastPathComponent
    }
  }

  private func choose(
    _ read: @escaping @Sendable () throws -> AvatarPicture, suggestedName: () -> String
  ) async {
    guard !isWorking else { return }
    isWorking = true
    failure = nil
    defer { isWorking = false }
    do {
      let chosen = try await Task.detached(priority: .userInitiated, operation: read).value
      picture = chosen
      face = chosen.face(longestSide: AvatarPictureCache.longestSide)
      if trimmedName.isEmpty {
        name = WatchText.head(
          suggestedName().trimmingCharacters(in: .whitespacesAndNewlines),
          ProtocolLimits.avatarNameChars)
      }
    } catch let problem as AvatarPictureFailure {
      failure = problem.message
    } catch {
      failure = "That file could not be read."
    }
  }

  /// Adds the chosen picture to the library. Returns the new avatar, or nil with `failure` set.
  public func add() async -> Avatar? {
    guard canAdd, let picture else { return nil }
    let attemptName = trimmedName
    let key: String
    if let pending = pendingAttempt, pending.name == attemptName, pending.picture == picture {
      key = pending.key
    } else {
      key = UUID().uuidString
      pendingAttempt = (attemptName, picture, key)
    }
    isWorking = true
    failure = nil
    defer { isWorking = false }
    do {
      let created = try await client.avatars.create(
        name: attemptName, picture: picture, cache: cache, idempotencyKey: key, through: client)
      discard()
      return created
    } catch {
      failure = error.localizedDescription
      return nil
    }
  }

  /// A failure of the way the picture came in, which is not the intake's own (a photo or file
  /// that did not load).
  func fail(_ reason: String) {
    guard !isWorking else { return }
    failure = reason
  }

  /// Forgets the chosen picture and its name.
  public func discard() {
    picture = nil
    face = nil
    name = ""
    failure = nil
    pendingAttempt = nil
  }
}
