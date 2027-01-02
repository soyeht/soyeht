import Foundation
import SoyehtAvatar
import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// A package of three files and an engine that serves it, in ranges, from memory.
@MainActor private final class FakeEngine: AvatarPackageReading {
  var files: [String: Data]
  var reads = 0
  /// Changes what a read answers, to play an engine that is wrong or has moved on.
  var tamper: (String, Data) -> Data = { $1 }
  var failure: (any Error)?
  /// The next reads that fail as a connection that is lost does, and then answer.
  var lost = 0
  var id = "a1"
  /// How many reads are being answered at once, and the most there were.
  var inFlight = 0
  var mostInFlight = 0

  init(files: [String: Data]) { self.files = files }

  static func sample(_ tag: UInt8) -> [String: Data] {
    let document = Data(#"{"files":[{"path":"base.png"},{"path":"eyes/blink.png"}]}"#.utf8)
    // The first picture is larger than a range of the wire, so it is read in two.
    let base = Data(repeating: tag, count: ProtocolLimits.attachmentPayloadBytes + 100)
    return [
      "avatar.json": document, "base.png": base,
      "eyes/blink.png": Data(repeating: tag &+ 1, count: 40),
    ]
  }

  var avatar: Avatar {
    let entries = files.map {
      AvatarPackageEntry(
        path: $0.key, bytes: UInt64($0.value.count), sha256: AvatarPackageFetch.sha256(of: $0.value)
      )
    }
    let listed = entries.sorted { $0.path < $1.path }.map {
      AvatarPackageFile(path: $0.path, bytes: String($0.bytes), sha256: $0.sha256)
    }
    return Avatar(
      avatarId: id, name: "Ada", kind: "uploaded", sourceHash: String(repeating: "0", count: 64),
      createdAt: "2026-12-09T00:00:00Z",
      build: AvatarBuild(
        state: "ready", packageHash: AvatarPackageFetch.packageHash(of: entries), files: listed))
  }

  func readPackageRange(
    avatarId: String, packageHash: String, path: String, offset: UInt64, length: Int
  ) async throws -> AvatarPackageChunk {
    reads += 1
    if let failure { throw failure }
    if lost > 0 {
      lost -= 1
      throw ClientFailure.disconnected
    }
    inFlight += 1
    mostInFlight = max(mostInFlight, inFlight)
    defer { inFlight -= 1 }
    try await Task.sleep(for: .milliseconds(2))
    let file = try #require(files[path])
    let end = min(Int(offset) + length, file.count)
    return AvatarPackageChunk(
      size: UInt64(file.count), data: tamper(path, file.subdata(in: Int(offset)..<end)))
  }
}

@MainActor private func library() -> (AvatarPackageLibrary, URL) {
  let root = FileManager.default.temporaryDirectory.appending(path: "faces-" + UUID().uuidString)
  return (AvatarPackageLibrary(faces: { AvatarFaces(root: root) }), root)
}

@MainActor @Test func aPackageIsReadInRangesCheckedAndKeptWhereThePanesReadFaces() async throws {
  let engine = FakeEngine(files: FakeEngine.sample(7))
  let (library, root) = library()
  defer { try? FileManager.default.removeItem(at: root) }
  var kept: [String] = []
  library.onKept = { kept.append($0) }

  let hash = try #require(try await library.bring(engine.avatar, reader: engine))
  #expect(hash == engine.avatar.build?.packageHash)
  #expect(engine.reads == 4)  // the document, the large picture in two ranges, the small one
  #expect(kept == ["a1"])
  #expect(library.faceVersion(for: "a1") == 1)
  #expect(await library.keptHash(for: "a1") == hash)
  let folder = root.appending(path: "a1", directoryHint: .isDirectory)
  #expect(AvatarFaces(root: root).folder(for: "a1") == folder)
  #expect(await library.keptFolder(for: "a1") == folder)
  #expect(
    try Data(contentsOf: folder.appending(path: "eyes/blink.png")) == engine.files["eyes/blink.png"]
  )
  // The package that is kept is not read again.
  _ = try await library.bring(engine.avatar, reader: engine)
  #expect(engine.reads == 4)
}

@MainActor @Test func aPackageThatDoesNotCheckOutIsNotKeptAndLeavesNothingBehind() async throws {
  let (library, root) = library()
  defer { try? FileManager.default.removeItem(at: root) }
  let engine = FakeEngine(files: FakeEngine.sample(3))
  engine.tamper = { path, data in
    path == "eyes/blink.png" ? Data(data.reversed().map { $0 &+ 1 }) : data
  }
  await #expect(throws: AvatarPackageFetchError.fileMismatch) {
    try await library.bring(engine.avatar, reader: engine)
  }
  #expect(await library.keptHash(for: "a1") == nil)
  #expect((try? FileManager.default.contentsOfDirectory(atPath: root.path)) ?? [] == [])

  var wrong = engine.avatar
  wrong.build?.packageHash = String(repeating: "a", count: 64)
  await #expect(throws: AvatarPackageFetchError.hashMismatch) {
    try await library.bring(wrong, reader: engine)
  }
  engine.failure = ClientFailure.remote(ErrorKind.stale_version.rawValue, "")
  await #expect(throws: AvatarPackageFetchFailure.superseded) {
    try await library.bring(engine.avatar, reader: engine)
  }
}

@MainActor @Test func aRemoteEnginesAvatarsNeverTouchThePackagesOfThisComputer() async throws {
  let (library, root) = library()
  defer { try? FileManager.default.removeItem(at: root) }
  let engine = FakeEngine(files: FakeEngine.sample(5))
  let hash = try #require(try await library.bring(engine.avatar, reader: engine))

  library.isLocal = false
  // Its list of avatars has none of this computer's, and a removal names one that is: neither
  // prunes or forgets, and a fetch for it reports that it failed.
  await library.forget(keeping: []).value
  await library.forget("a1").value
  await #expect(throws: AvatarPackageFetchFailure.remoteEngine) {
    try await library.bring(engine.avatar, reader: engine)
  }
  #expect(await library.keptFolder(for: "a1") == nil)
  library.isLocal = true
  #expect(await library.keptHash(for: "a1") == hash)
}

@MainActor @Test func aNewPackageReplacesTheOneKeptAndAnAvatarThatIsGoneTakesItsPackageWithIt()
  async throws
{
  let (library, root) = library()
  defer { try? FileManager.default.removeItem(at: root) }
  let first = FakeEngine(files: FakeEngine.sample(1))
  let second = FakeEngine(files: FakeEngine.sample(2))
  _ = try await library.bring(first.avatar, reader: first)
  _ = try await library.bring(second.avatar, reader: second)
  #expect(await library.keptHash(for: "a1") == second.avatar.build?.packageHash)
  #expect(await library.keptFolder(for: "a1") != nil)
  let base = try Data(contentsOf: root.appending(path: "a1/base.png"))
  #expect(base.first == 2)

  await library.forget(keeping: ["other"]).value
  #expect(await library.keptHash(for: "a1") == nil)
}

@MainActor @Test func aRelayIsGivenWhatTheDeviceHoldsWhenTheEngineCannotBeAsked() async throws {
  let root = FileManager.default.temporaryDirectory.appending(path: "relay-" + UUID().uuidString)
  defer { try? FileManager.default.removeItem(at: root) }
  let client = EngineClient(socket: "/tmp/avatar-relay.sock")
  client.avatarPackages.faces = { AvatarFaces(root: root) }
  let (older, newer) = (
    FakeEngine(files: FakeEngine.sample(1)), FakeEngine(files: FakeEngine.sample(2))
  )
  try await client.avatarPackages.bring(older.avatar, reader: older)
  client.avatars.load(AvatarListResult(avatars: [newer.avatar], bindings: []))
  client.requestStub = { _, _ in throw ClientFailure.disconnected }
  client.avatarPackages.settle(in: client, listed: false)

  // The engine has another package and cannot be asked for it: the folder of the one held is given.
  let folder = try await client.avatarPackages.currentAvatarPackageFolder("a1")
  #expect(folder == root.appending(path: "a1", directoryHint: .isDirectory))
  #expect(await client.avatarPackages.keptHash(for: "a1") == older.avatar.build?.packageHash)
  // An avatar nobody knows has none to give.
  #expect(try await client.avatarPackages.currentAvatarPackageFolder("nobody") == nil)
}

@MainActor private func binding(_ avatarId: String) -> AvatarBinding {
  AvatarBinding(
    workspaceId: "w-" + avatarId, avatarId: avatarId, harness: "claude", persona: "", revision: "1")
}

@MainActor @Test func packagesAreFetchedOneAtATimeAndAFailureThatMayPassIsTriedAgain() async throws
{
  let (library, root) = library()
  defer { try? FileManager.default.removeItem(at: root) }
  library.retryBase = .milliseconds(1)
  let (first, second, both) = twoAvatars()
  first.lost = 2
  library.reconcile(
    avatars: [first.avatar, second.avatar], bindings: [binding("a1"), binding("a2")], reader: both)
  for _ in 0..<2000 {
    let kept = [await library.keptHash(for: "a1"), await library.keptHash(for: "a2")]
    if kept.allSatisfy({ $0 != nil }) { break }
    try await Task.sleep(for: .milliseconds(5))
  }
  #expect(await library.keptHash(for: "a1") != nil)
  #expect(await library.keptHash(for: "a2") != nil)
  #expect(max(first.mostInFlight, second.mostInFlight, both.mostInFlight) == 1)
}

/// The avatars "a1" and "a2", and the one engine that answers for both.
@MainActor private func twoAvatars() -> (FakeEngine, FakeEngine, BothAvatars) {
  let first = FakeEngine(files: FakeEngine.sample(1))
  let second = FakeEngine(files: FakeEngine.sample(2))
  second.id = "a2"
  return (first, second, BothAvatars(first, second))
}

/// One engine that serves the packages of two avatars, and counts the reads of both at once.
@MainActor private final class BothAvatars: AvatarPackageReading {
  let engines: [String: FakeEngine]
  var inFlight = 0
  var mostInFlight = 0

  init(_ first: FakeEngine, _ second: FakeEngine) {
    engines = [first.id: first, second.id: second]
  }

  func readPackageRange(
    avatarId: String, packageHash: String, path: String, offset: UInt64, length: Int
  ) async throws -> AvatarPackageChunk {
    inFlight += 1
    mostInFlight = max(mostInFlight, inFlight)
    defer { inFlight -= 1 }
    return try await engines[avatarId]!.readPackageRange(
      avatarId: avatarId, packageHash: packageHash, path: path, offset: offset, length: length)
  }
}

/// An engine that has had two packages: it answers for the one a read names by its hash.
@MainActor private final class ByHash: AvatarPackageReading {
  var engines: [String: FakeEngine] = [:]

  func readPackageRange(
    avatarId: String, packageHash: String, path: String, offset: UInt64, length: Int
  ) async throws -> AvatarPackageChunk {
    try await engines[packageHash]!.readPackageRange(
      avatarId: avatarId, packageHash: packageHash, path: path, offset: offset, length: length)
  }
}

@MainActor @Test func aNewerPackageAnnouncedWhileOneIsBeingFetchedIsFetchedToo() async throws {
  let (library, root) = library()
  defer { try? FileManager.default.removeItem(at: root) }
  let (older, newer) = (
    FakeEngine(files: FakeEngine.sample(1)), FakeEngine(files: FakeEngine.sample(2))
  )
  let reader = ByHash()
  reader.engines = [
    try #require(older.avatar.build?.packageHash): older,
    try #require(newer.avatar.build?.packageHash): newer,
  ]
  let bound = [binding("a1")]
  library.reconcile(avatars: [older.avatar], bindings: bound, reader: reader)
  library.reconcile(avatars: [newer.avatar], bindings: bound, reader: reader)
  for _ in 0..<2000 where !library.isIdle { try await Task.sleep(for: .milliseconds(5)) }
  #expect(await library.keptHash(for: "a1") == newer.avatar.build?.packageHash)
}

/// A fetch queued or waiting to retry when its client goes: with a stop, as a phone that pairs again
/// does, and with none, as when the client is let go. Either way the fetch ends, the client is
/// freed, and nothing asks a client that is gone.
@MainActor @Test(arguments: [true, false])
func aClientThatIsGoneWhileAFetchWaitsToRetryEndsItAndTrapsNothing(stopped: Bool) async throws {
  let root = FileManager.default.temporaryDirectory.appending(path: "gone-" + UUID().uuidString)
  defer { try? FileManager.default.removeItem(at: root) }
  var client: EngineClient? = EngineClient(socket: "/tmp/avatar-gone.sock")
  weak var weakClient = client
  let library = try #require(client).avatarPackages
  library.faces = { AvatarFaces(root: root) }
  // Stopped, the fetch waits a minute to retry and the stop ends it; not stopped, it retries at once
  // against a client that is gone and gives up after its tries.
  library.retryBase = stopped ? .seconds(60) : .milliseconds(1)
  let packages = FakeEngine(files: FakeEngine.sample(1))
  try #require(client).engineCapabilities = ["avatars"]
  try #require(client).avatars.load(
    AvatarListResult(avatars: [packages.avatar], bindings: [binding("a1")]))
  try #require(client).requestStub = { _, _ in throw ClientFailure.disconnected }
  library.settle(in: try #require(client), listed: false)
  if stopped {
    try await Task.sleep(for: .milliseconds(200))
    #expect(!library.isIdle)
    client?.stop()
  }
  client = nil
  await settle { library.isIdle }
  #expect(library.isIdle)
  #expect(weakClient == nil)
  #expect(await library.keptHash(for: "a1") == nil)
}

@MainActor @Test func aFetchThatFailsForGoodIsReportedPerAvatarAndRetriedWhenAppropriate()
  async throws
{
  let root = FileManager.default.temporaryDirectory.appending(path: "fail-" + UUID().uuidString)
  defer { try? FileManager.default.removeItem(at: root) }
  let client = EngineClient(socket: "/tmp/avatar-fail.sock")
  client.engineCapabilities = ["avatars"]
  let library = client.avatarPackages
  library.faces = { AvatarFaces(root: root) }
  library.retryBase = .milliseconds(1)

  let (first, second, both) = twoAvatars()
  first.failure = AvatarPackageFetchFailure.badAnswer
  client.avatars.load(
    AvatarListResult(
      avatars: [first.avatar, second.avatar], bindings: [binding("a1"), binding("a2")]))
  library.reconcile(
    avatars: [first.avatar, second.avatar], bindings: [binding("a1"), binding("a2")], reader: both)
  await settle { library.isIdle }

  let host = AvatarClientHost(client)
  #expect(library.fetchFailed(for: "a1"))
  #expect(!library.fetchFailed(for: "a2"))
  #expect(host.faceCaption(of: "a1") == AvatarBuildText.fetchFailed)
  #expect(host.canRetryFace(of: "a1"))
  #expect(!host.canRetryFace(of: "a2"))

  // Reconciling the same package does not retry automatically.
  let readsBefore = first.reads
  library.reconcile(avatars: [first.avatar], bindings: [binding("a1")], reader: first)
  await settle { library.isIdle }
  #expect(first.reads == readsBefore)
  #expect(library.fetchFailed(for: "a1"))

  // One that a newer package took the place of did not fail.
  let older = FakeEngine(files: FakeEngine.sample(5))
  older.id = "a2"
  older.failure = AvatarPackageFetchFailure.superseded
  library.reconcile(avatars: [older.avatar], bindings: [binding("a2")], reader: older)
  await settle { library.isIdle }
  #expect(!library.fetchFailed(for: "a2"))

  // A new package clears the failure and is fetched.
  let newer = FakeEngine(files: FakeEngine.sample(3))
  library.reconcile(avatars: [newer.avatar], bindings: [binding("a1")], reader: newer)
  await settle { library.isIdle }
  #expect(!library.fetchFailed(for: "a1"))
  #expect(await library.keptHash(for: "a1") == newer.avatar.build?.packageHash)

  // A new connection (listed) or an explicit retry tries again.
  let broken = FakeEngine(files: FakeEngine.sample(4))
  broken.failure = AvatarPackageFetchFailure.badAnswer
  client.avatars.load(AvatarListResult(avatars: [broken.avatar], bindings: [binding("a1")]))
  library.reconcile(avatars: [broken.avatar], bindings: [binding("a1")], reader: broken)
  await settle { library.isIdle }
  #expect(library.fetchFailed(for: "a1"))

  var stubCalls = 0
  client.requestStub = { _, _ in
    stubCalls += 1
    throw ClientFailure.invalidFrame
  }
  library.settle(in: client, listed: true)
  await settle { library.isIdle }
  #expect(stubCalls == 1)
  #expect(library.fetchFailed(for: "a1"))

  host.retryFace(of: "a1")
  await settle { library.isIdle }
  #expect(stubCalls == 2)
  #expect(library.fetchFailed(for: "a1"))
}

@MainActor @Test func aRemoteEnginesReadyFaceSaysNoPictureInsteadOfOnItsWay() {
  let client = EngineClient(socket: "/tmp/avatar-remote-caption.sock")
  client.avatarPackages.isLocal = false
  let ready = FakeEngine(files: FakeEngine.sample(1)).avatar
  client.avatars.load(AvatarListResult(avatars: [ready], bindings: [binding("a1")]))
  let host = AvatarClientHost(client)
  #expect(host.faceCaption(of: "a1") == AvatarBuildText.noPicture)
  client.avatarPackages.isLocal = true
  #expect(host.faceCaption(of: "a1") == AvatarBuildText.onItsWay)
}

@MainActor private final class GatedReader: AvatarPackageReading {
  var entered: CheckedContinuation<Void, Never>?
  var release: CheckedContinuation<Void, Never>?
  var didEnter = false
  var error: any Error

  init(error: any Error) { self.error = error }

  func waitEntered() async {
    if !didEnter { await withCheckedContinuation { entered = $0 } }
  }

  func readPackageRange(
    avatarId: String, packageHash: String, path: String, offset: UInt64, length: Int
  ) async throws -> AvatarPackageChunk {
    didEnter = true
    entered?.resume()
    entered = nil
    await withCheckedContinuation { release = $0 }
    throw error
  }
}

@MainActor @Test func aCancelledFetchFromAnEarlierConnectionDoesNotClearTheNewOne() async {
  let (library, root) = library()
  defer {
    // ignored: best-effort cleanup of test directory
    try? FileManager.default.removeItem(at: root)
  }
  library.retryBase = .seconds(60)
  let avatar = FakeEngine(files: FakeEngine.sample(1)).avatar
  let first = GatedReader(error: CancellationError())
  let second = GatedReader(error: ClientFailure.disconnected)

  library.reconcile(avatars: [avatar], bindings: [binding("a1")], reader: first)
  await first.waitEntered()
  library.stop()

  library.reconcile(avatars: [avatar], bindings: [binding("a1")], reader: second)
  first.release?.resume()
  await second.waitEntered()
  second.release?.resume()
  // Let task 2 finish its failed attempt and enter retry sleep while task 1 has exited.
  for _ in 0..<10 { await Task.yield() }
  #expect(!library.isIdle)

  library.stop()
  await settle { library.isIdle }
  #expect(library.isIdle)
}

@MainActor @Test func aNonReadyRebuildForgetsTheCachedPackageAndNotifiesPanes() async throws {
  let root = FileManager.default.temporaryDirectory.appending(path: "rebuild-" + UUID().uuidString)
  defer {
    do {
      try FileManager.default.removeItem(at: root)
    } catch {
      // ignored: best-effort cleanup of test directory
    }
  }
  let client = EngineClient(socket: "/tmp/avatar-rebuild.sock")
  client.engineCapabilities = ["avatars"]
  let library = client.avatarPackages
  library.faces = { AvatarFaces(root: root) }
  let engine = FakeEngine(files: FakeEngine.sample(1))
  let ready = engine.avatar
  var failed = ready
  failed.build = AvatarBuild(state: "failed", failure: "no_face")

  client.avatars.load(AvatarListResult(avatars: [ready], bindings: [binding("a1")]))
  _ = try await library.bring(ready, reader: engine)
  library.settle(in: client, listed: false)
  #expect(await library.keptHash(for: "a1") != nil)
  var notified: [String] = []
  library.onKept = { notified.append($0) }
  let versionBefore = library.faceVersion(for: "a1")

  library.reconcile(avatars: [failed], bindings: [binding("a1")], reader: engine)
  await settle { library.faceVersion(for: "a1") > versionBefore }
  #expect(await library.keptHash(for: "a1") == nil)
  #expect(notified == ["a1"])

  _ = try await library.bring(ready, reader: engine)
  client.avatars.load(AvatarListResult(avatars: [failed], bindings: [binding("a1")]))
  #expect(try await library.currentAvatarPackageFolder("a1") == nil)
  #expect(await library.keptHash(for: "a1") == nil)

  _ = try await library.bring(ready, reader: engine)
  let versionListed = library.faceVersion(for: "a1")
  library.settle(in: client, listed: true)
  await settle { library.faceVersion(for: "a1") > versionListed }
  #expect(await library.keptHash(for: "a1") == nil)
}

@MainActor private final class PausingReader: AvatarPackageReading {
  let engine: FakeEngine
  let entered = HeldGate()
  let release = HeldGate()
  var reads = 0

  init(_ engine: FakeEngine) { self.engine = engine }

  func readPackageRange(
    avatarId: String, packageHash: String, path: String, offset: UInt64, length: Int
  ) async throws -> AvatarPackageChunk {
    reads += 1
    if reads == 1 {
      await entered.open()
      await release.wait()
    }
    return try await engine.readPackageRange(
      avatarId: avatarId, packageHash: packageHash, path: path, offset: offset, length: length)
  }
}

@MainActor @Test(arguments: [true, false])
func forgetCancelsARunningDownloadWithoutInstallingTheStalePackage(byId: Bool) async throws {
  let (library, root) = library()
  defer {
    do {
      try FileManager.default.removeItem(at: root)
    } catch {
      // ignored: best-effort cleanup of test directory
    }
  }
  let engine = FakeEngine(files: FakeEngine.sample(9))
  let reader = PausingReader(engine)
  var notified: [String] = []
  library.onKept = { notified.append($0) }

  let bringing = Task { try await library.bring(engine.avatar, reader: reader) }
  await reader.entered.wait()
  let forgetting = byId ? library.forget("a1") : library.forget(keeping: ["other"])
  await reader.release.open()

  await #expect(throws: CancellationError.self) { _ = try await bringing.value }
  await forgetting.value
  #expect(reader.reads == 1)
  #expect(await library.keptHash(for: "a1") == nil)
  #expect(notified.isEmpty)
}
