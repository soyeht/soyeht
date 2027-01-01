import Foundation
import Testing
import os

@testable import SoyehtClient

private final class WindingInstaller: Sendable {
  struct Counts {
    var started = 0
    var active = 0
    var maxConcurrent = 0
    var installed = false
    var hasFiles = false
  }

  let counts: OSAllocatedUnfairLock<Counts>
  let firstGate = HeldGate()

  init(installed: Bool = false) {
    counts = OSAllocatedUnfairLock(initialState: Counts(installed: installed))
  }

  @MainActor func makeStore() -> DictationModelStore {
    let info = DictationModelInfo(
      sizeDescription: "1 MB",
      licenseName: "Test",
      install: { [self] _ in
        let run = counts.withLock { state -> Int in
          state.started += 1
          state.active += 1
          state.maxConcurrent = max(state.maxConcurrent, state.active)
          return state.started
        }
        defer { counts.withLock { $0.active -= 1 } }
        if run == 1 {
          await firstGate.wait()
          counts.withLock { $0.hasFiles = true }
          try Task.checkCancellation()
        }
        counts.withLock { $0.installed = true }
      },
      isInstalled: { [self] in counts.withLock { $0.installed } },
      remove: { [self] in
        counts.withLock {
          $0.installed = false
          $0.hasFiles = false
        }
      },
      hasFiles: { [self] in counts.withLock { $0.hasFiles } }
    )
    return DictationModelStore(info)
  }

  var state: Counts { counts.withLock { $0 } }
}

@MainActor private func windingStore(installed: Bool = false) async throws -> (
  WindingInstaller, DictationModelStore
) {
  let installer = WindingInstaller(installed: installed)
  let store = installer.makeStore()
  if installed { store.loadIfInstalled() } else { store.install() }
  try await waitUntil { installer.state.started == 1 }
  return (installer, store)
}

@MainActor @Test func installWhileWindingDownWaitsForCancelledRunThenStarts() async throws {
  let (installer, store) = try await windingStore()
  store.cancel()
  var readyCalled = false
  store.install { readyCalled = true }

  #expect(store.phase.isBusy)
  for _ in 0..<20 { await Task.yield() }
  #expect(installer.state.started == 1 && installer.state.maxConcurrent == 1)

  await installer.firstGate.open()
  try await waitUntil { store.phase == .ready }
  #expect(installer.state.started == 2 && installer.state.maxConcurrent == 1)
  #expect(readyCalled)
}

@MainActor @Test func cancellingPendingInstallPreventsSecondRunAfterWindDown() async throws {
  let (installer, store) = try await windingStore()
  store.cancel()
  store.install()
  #expect(store.phase.isBusy)

  store.cancel()
  #expect(store.phase == .notInstalled)

  await installer.firstGate.open()
  try await waitUntil { store.hasPartialFiles }
  #expect(installer.state.started == 1 && store.phase == .notInstalled)
}

@MainActor @Test func cancellingInstalledLoadWaitsForWindDownBeforeReloading() async throws {
  let (installer, store) = try await windingStore(installed: true)
  store.cancel()
  for _ in 0..<20 { await Task.yield() }
  #expect(installer.state.started == 1 && installer.state.maxConcurrent == 1)

  await installer.firstGate.open()
  try await waitUntil { store.phase == .ready }
  #expect(installer.state.started == 2 && installer.state.maxConcurrent == 1)
}
