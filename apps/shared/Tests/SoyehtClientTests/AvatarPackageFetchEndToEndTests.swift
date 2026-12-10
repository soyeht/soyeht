#if os(macOS)
  import Foundation
  import SoyehtAvatar
  import SoyehtProtocol
  import Testing

  @testable import SoyehtClient

  /// A package the real engine built (with the stand-in program of the test engine), fetched over
  /// the wire while plain requests are in flight on the same connection. The engine queues the
  /// frames of an attachment with its answer and the plain answers on another queue it serves first,
  /// so plain answers arrive between the frames and the answer: the fetch must still complete, and
  /// the connection must stay.
  @MainActor @Test func aPackageTheEngineBuiltIsFetchedWhilePlainRequestsAreInFlight() async throws
  {
    guard let fixture = EngineFixture() else { return }
    fixture.engineProgram = "soyeht-engine-test"
    fixture.engineEnvironment = ["SOYEHT_TEST_AVATAR_BUILDER": "1"]
    let client = EngineClient(socket: fixture.socketPath)
    let faces = fixture.directory.appendingPathComponent("faces")
    defer { fixture.tearDown(client) }
    try await fixture.start()
    client.start()
    do { try await until { client.connected } } catch {
      Issue.record("Client connection: \(client.connectionText) \(fixture.logText.suffix(600))")
      throw error
    }
    client.avatarPackages.faces = { AvatarFaces(root: faces) }

    let picture = try AvatarPicture.prepare(from: encodedImage(width: 8, height: 8))
    let avatar = try await client.avatars.create(
      name: "Ada", picture: picture, cache: AvatarPictureCache(root: faces), through: client)
    let frames = fixture.directory.appendingPathComponent("frames")
    try FileManager.default.createDirectory(at: frames, withIntermediateDirectories: true)
    _ = try await client.mutation(
      .avatarBuild,
      AvatarBuildParams(
        avatarId: avatar.avatarId, framesFolder: frames.path, idempotencyKey: UUID().uuidString))
    try await until { client.avatars.avatar(avatar.avatarId)?.build?.state == "ready" }
    let build = try #require(client.avatars.avatar(avatar.avatarId)?.build)
    let listed = try #require(build.files)
    #expect(listed.map(\.path).sorted() == ["avatar.json", "base.png", "eyes/blink.png"])

    let revision = client.connectionRevision
    var fetching = true
    let plain = Task { @MainActor () -> Int in
      var answers = 0
      while fetching {
        _ = try await client.request(.engineStatus, .object([:]))
        answers += 1
      }
      return answers
    }
    let folder: URL?
    do {
      folder = try await client.avatarPackages.currentAvatarPackageFolder(avatar.avatarId)
    } catch {
      fetching = false
      _ = try? await plain.value
      throw error
    }
    fetching = false
    #expect(try await plain.value > 0)

    #expect(client.connected && client.connectionRevision == revision)
    let kept = try #require(folder)
    #expect(await client.avatarPackages.keptHash(for: avatar.avatarId) == build.packageHash)
    for file in listed {
      let bytes = try Data(contentsOf: kept.appendingPathComponent(file.path))
      #expect(String(bytes.count) == file.bytes)
      #expect(AvatarPackageFetch.sha256(of: bytes) == file.sha256)
    }
  }
#endif
