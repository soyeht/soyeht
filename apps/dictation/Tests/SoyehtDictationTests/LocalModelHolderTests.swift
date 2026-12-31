import Foundation
import Testing

@testable import SoyehtDictation

/// What a model's load did, counted from any thread.
private final class Loads: @unchecked Sendable {
  private let lock = NSLock()
  private var started = 0
  private var released = false

  var count: Int { lock.withLock { started } }
  func begin() { lock.withLock { started += 1 } }
  var isReleased: Bool { lock.withLock { released } }
  func release() { lock.withLock { released = true } }
}

private func holder(_ loads: Loads, ignoringCancellation: Bool) -> (LocalModelHolder<Int>, URL) {
  let root = FileManager.default.temporaryDirectory
    .appendingPathComponent("holder-\(UUID().uuidString)", isDirectory: true)
  let location = ModelCacheLocation(modelId: "aufklarer/Test", base: root)
  let holder = LocalModelHolder<Int>(location: location) { installed, directory, _ in
    loads.begin()
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    if loads.count == 1 {
      if ignoringCancellation {
        // A stretch of work that never looks at cancellation.
        while !loads.isReleased { try? await Task.sleep(for: .milliseconds(5)) }
      } else {
        try await Task.sleep(for: .seconds(60))
      }
    }
    return 7
  }
  return (holder, root)
}

private func waitUntil(_ condition: () -> Bool) async {
  for _ in 0..<400 where !condition() { try? await Task.sleep(for: .milliseconds(5)) }
}

/// An install that has begun to load, and is then cancelled.
private func cancelled(_ holder: LocalModelHolder<Int>, _ loads: Loads) async -> Task<
  Void, any Error
> {
  let first = Task { try await holder.install { _ in } }
  await waitUntil { loads.count == 1 }
  first.cancel()
  return first
}

@Test func aNewInstallAfterCancelWaitsForTheCancelledOneAndSucceeds() async throws {
  let loads = Loads()
  let (holder, root) = holder(loads, ignoringCancellation: false)
  // Best-effort cleanup of the temporary test directory.
  defer { try? FileManager.default.removeItem(at: root) }
  let first = await cancelled(holder, loads)

  try await holder.install { _ in }

  #expect(loads.count == 2 && holder.isInstalled && holder.current == 7)
  await #expect(throws: CancellationError.self) { try await first.value }
}

@Test func aCancelThatArrivesDuringAStretchThatIgnoresItLeavesNothingInstalled() async throws {
  let loads = Loads()
  let (holder, root) = holder(loads, ignoringCancellation: true)
  // Best-effort cleanup of the temporary test directory.
  defer { try? FileManager.default.removeItem(at: root) }
  let first = await cancelled(holder, loads)
  loads.release()

  await #expect(throws: CancellationError.self) { try await first.value }
  #expect(!holder.isInstalled && holder.current == nil)

  // And Install starts again from there.
  try await holder.install { _ in }
  #expect(holder.isInstalled && holder.current == 7)
}

@Test func readyReturnsNilWhenNotInstalledWaitsWhenInstalledAndThrowsOnFailure() async throws {
  struct Broken: Error {}
  let root = FileManager.default.temporaryDirectory
    .appendingPathComponent("holder-ready-\(UUID().uuidString)", isDirectory: true)
  // Best-effort cleanup of the temporary test directory.
  defer { try? FileManager.default.removeItem(at: root) }
  let location = ModelCacheLocation(modelId: "aufklarer/Test", base: root)
  let loads = Loads()
  let working = LocalModelHolder<Int>(location: location) { _, _, _ in
    loads.begin()
    return 42
  }
  #expect(try await working.ready() == nil)
  #expect(loads.count == 0)

  try FileManager.default.createDirectory(at: location.directory, withIntermediateDirectories: true)
  try location.markInstalled()
  #expect(try await working.ready() == 42)
  #expect(loads.count == 1)
  try await working.install { _ in }
  #expect(loads.count == 1 && working.current == 42)
  // Its files are gone: Install fetches them again, although the model is still in memory.
  try location.removeAll()
  try FileManager.default.createDirectory(at: location.directory, withIntermediateDirectories: true)
  try await working.install { _ in }
  #expect(loads.count == 2 && working.isInstalled)

  let failing = LocalModelHolder<Int>(location: location) { _, _, _ in throw Broken() }
  await #expect(throws: Broken.self) { try await failing.ready() }
}

/// The holder of a model that is on the disk. Its load runs `load`, and never may download.
private func installed(
  _ loads: Loads, load: @escaping @Sendable () async throws -> Int
) throws -> (LocalModelHolder<Int>, ModelCacheLocation, URL) {
  let root = FileManager.default.temporaryDirectory
    .appendingPathComponent("holder-installed-\(UUID().uuidString)", isDirectory: true)
  let location = ModelCacheLocation(modelId: "aufklarer/Test", base: root)
  try FileManager.default.createDirectory(at: location.directory, withIntermediateDirectories: true)
  try location.markInstalled()
  let holder = LocalModelHolder<Int>(location: location) { installed, _, _ in
    #expect(installed, "ready() must only load from disk")
    loads.begin()
    return try await load()
  }
  return (holder, location, root)
}

@Test func cancellingOneReadyWaiterDoesNotCancelSharedLoadOrOtherWaiters() async throws {
  let loads = Loads()
  let (holder, _, root) = try installed(loads) {
    while !loads.isReleased {
      try Task.checkCancellation()
      try await Task.sleep(for: .milliseconds(5))
    }
    return 99
  }
  // Best-effort cleanup of the temporary test directory.
  defer { try? FileManager.default.removeItem(at: root) }
  let owner = Task { try await holder.install { _ in } }
  await waitUntil { loads.count == 1 }
  let waiterA = Task { try await holder.ready() }
  let waiterB = Task { try await holder.ready() }
  try await Task.sleep(for: .milliseconds(20))

  waiterB.cancel()
  await #expect(throws: CancellationError.self) { try await waiterB.value }

  loads.release()
  try await owner.value
  #expect(try await waiterA.value == 99)
  #expect(loads.count == 1 && holder.current == 99)
}

@Test func readyNeverDownloadsNeverResurrectsRemovedModelAndCachesOfflineFailure() async throws {
  struct Broken: Error {}
  let loads = Loads()
  let (holder, location, root) = try installed(loads) {
    // Simulate a load that ignores cancellation until released.
    while !loads.isReleased { try? await Task.sleep(for: .milliseconds(5)) }
    return 7
  }
  // Best-effort cleanup of the temporary test directory.
  defer { try? FileManager.default.removeItem(at: root) }
  let waiting = Task { try await holder.ready() }
  await waitUntil { loads.count == 1 }
  try holder.remove()
  loads.release()
  #expect(try await waiting.value == nil)
  #expect(!holder.isInstalled && holder.current == nil)

  // A failed offline load is remembered and not retried on every sentence.
  try FileManager.default.createDirectory(at: location.directory, withIntermediateDirectories: true)
  try location.markInstalled()
  let failLoads = Loads()
  let failing = LocalModelHolder<Int>(location: location) { installed, _, _ in
    #expect(installed)
    failLoads.begin()
    throw Broken()
  }
  await #expect(throws: Broken.self) { try await failing.ready() }
  await #expect(throws: Broken.self) { try await failing.ready() }
  #expect(failLoads.count == 1)
}
