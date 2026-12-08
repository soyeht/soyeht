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
  defer { try? FileManager.default.removeItem(at: root) }
  let first = await cancelled(holder, loads)

  try await holder.install { _ in }

  #expect(loads.count == 2 && holder.isInstalled && holder.current == 7)
  await #expect(throws: CancellationError.self) { try await first.value }
}

@Test func aCancelThatArrivesDuringAStretchThatIgnoresItLeavesNothingInstalled() async throws {
  let loads = Loads()
  let (holder, root) = holder(loads, ignoringCancellation: true)
  defer { try? FileManager.default.removeItem(at: root) }
  let first = await cancelled(holder, loads)
  loads.release()

  await #expect(throws: CancellationError.self) { try await first.value }
  #expect(!holder.isInstalled && holder.current == nil)

  // And Install starts again from there.
  try await holder.install { _ in }
  #expect(holder.isInstalled && holder.current == 7)
}
