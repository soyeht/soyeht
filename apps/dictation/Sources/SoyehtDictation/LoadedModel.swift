import Foundation
import SoyehtClient
import os

/// The copy of a model loaded in this process, readable from any thread.
final class LoadedModel<Model>: @unchecked Sendable {
  private let lock = NSLock()
  private var model: Model?

  var current: Model? { lock.withLock { model } }

  func set(_ loaded: Model) {
    lock.withLock { model = loaded }
  }

  func clear() {
    lock.withLock { model = nil }
  }

  /// Drops the loaded model and deletes the files and the folders around them, which frees the
  /// disk and leaves nothing behind.
  func remove(files location: ModelCacheLocation) throws {
    clear()
    try location.removeAll()
  }
}

/// A model that downloads on request and loads into this process: where its files live, the copy
/// loaded, and the install the model catalogues call. Each model says only how it is loaded.
///
/// The model is loaded from disk with no network when it is installed, and downloaded first when it
/// is not: the app only reaches the download branch from the Install button.
class LocalModelHolder<Model>: @unchecked Sendable {
  /// Loads the model. `installed` says its files are already in `directory`, so nothing may be
  /// fetched; `report` tells the install how far it is.
  typealias Load =
    @Sendable (
      _ installed: Bool, _ directory: URL,
      _ report: @escaping @Sendable (DictationModelStage) -> Void
    ) async throws -> Model

  private struct State {
    var installing: (id: Int, task: Task<Void, any Error>)?
    var nextTask = 0
    /// Bumped on every `remove()`, so a load that was in flight cannot put its model back.
    var generation = 0
    /// The error of the last failed load of an installed model, so sentences do not retry it.
    var lastFailure: (any Error)?
  }

  private struct WaitState {
    var continuation: CheckedContinuation<Void, any Error>?
    var cancelled = false
  }

  private let loaded = LoadedModel<Model>()
  private let location: ModelCacheLocation
  private let load: Load
  private let state = OSAllocatedUnfairLock(initialState: State())

  init(location: ModelCacheLocation, load: @escaping Load) {
    self.location = location
    self.load = load
  }

  var current: Model? { loaded.current }

  var isInstalled: Bool { location.isInstalled }
  var hasFiles: Bool { location.hasFiles }

  /// The loaded model, waiting for an installed one to finish loading first. Cancelling the caller
  /// cancels only its wait, never the shared load; it never downloads from the network.
  func ready() async throws -> Model? {
    if let model = current { return model }
    while isInstalled {
      if let stale = staleTask() {
        do {
          try await wait(for: stale)
        } catch is CancellationError {
          try Task.checkCancellation()
        } catch {
          // The stale task ended with an error; loop to inspect the current state.
        }
        continue
      }
      let next: Result<Task<Void, any Error>, any Error> = state.withLock { state in
        if let running = state.installing?.task { return .success(running) }
        if let failure = state.lastFailure { return .failure(failure) }
        return .success(startLocked(&state, offlineOnly: true, report: { _ in }))
      }
      let task = try next.get()
      do {
        try await wait(for: task)
        return current
      } catch is CancellationError where task.isCancelled {
        // The shared load was stopped (the model was removed, an install was cancelled), not
        // this wait: look at what is there now.
        try Task.checkCancellation()
      }
    }
    return nil
  }

  func install(report: @escaping @Sendable (DictationModelStage) -> Void) async throws {
    if current != nil, isInstalled { return }
    while true {
      // An install that was cancelled may still be winding down. A new one waits for it to end
      // and then starts its own, so it never inherits the cancellation.
      if let stale = staleTask() {
        _ = await stale.result
        continue
      }
      let task = state.withLock { state -> Task<Void, any Error> in
        state.lastFailure = nil
        if let running = state.installing?.task { return running }
        return startLocked(&state, offlineOnly: false, report: report)
      }
      // The install runs in a task of its own so a second call can join it; stopping the caller
      // (the Cancel button) must stop that task too.
      try await withTaskCancellationHandler {
        try await task.value
      } onCancel: {
        task.cancel()
      }
      return
    }
  }

  private func staleTask() -> Task<Void, any Error>? {
    state.withLock { $0.installing?.task.isCancelled == true ? $0.installing?.task : nil }
  }

  private func startLocked(
    _ state: inout State, offlineOnly: Bool,
    report: @escaping @Sendable (DictationModelStage) -> Void
  ) -> Task<Void, any Error> {
    state.nextTask += 1
    let id = state.nextTask
    let generation = state.generation
    let started = Task {
      defer { self.state.withLock { if $0.installing?.id == id { $0.installing = nil } } }
      try await self.perform(report: report, offlineOnly: offlineOnly, generation: generation)
    }
    state.installing = (id, started)
    return started
  }

  private func wait(for task: Task<Void, any Error>) async throws {
    let waiter = OSAllocatedUnfairLock(initialState: WaitState())
    try await withTaskCancellationHandler {
      try await withCheckedThrowingContinuation { continuation in
        let alreadyCancelled = waiter.withLock { state -> Bool in
          if state.cancelled || Task.isCancelled {
            state.cancelled = true
            return true
          }
          state.continuation = continuation
          return false
        }
        if alreadyCancelled {
          continuation.resume(throwing: CancellationError())
          return
        }
        Task {
          let result = await task.result
          waiter.withLock { state -> CheckedContinuation<Void, any Error>? in
            defer { state.continuation = nil }
            return state.continuation
          }?.resume(with: result)
        }
      }
    } onCancel: {
      waiter.withLock { state -> CheckedContinuation<Void, any Error>? in
        state.cancelled = true
        defer { state.continuation = nil }
        return state.continuation
      }?.resume(throwing: CancellationError())
    }
  }

  private func perform(
    report: @escaping @Sendable (DictationModelStage) -> Void,
    offlineOnly: Bool, generation: Int
  ) async throws {
    let installed = offlineOnly ? true : location.isInstalled
    if offlineOnly, !location.isInstalled { return }
    // Not installed is the person pressing Install: the only branch that downloads.
    if !installed { location.keepOutOfBackups() }
    let model: Model
    do {
      model = try await load(installed, location.directory, report)
    } catch {
      if !(error is CancellationError), installed {
        state.withLock { if $0.generation == generation { $0.lastFailure = error } }
      }
      throw error
    }
    // A stretch of the download that does not look at cancellation can end after Cancel: the
    // model is then neither marked as installed nor kept loaded.
    try Task.checkCancellation()
    if !installed {
      try location.markInstalled()
    } else if !location.isInstalled {
      return
    }
    state.withLockUnchecked {
      guard $0.generation == generation, location.isInstalled else { return }
      $0.lastFailure = nil
      loaded.set(model)
    }
  }

  func remove() throws {
    let running = state.withLock { state -> Task<Void, any Error>? in
      state.generation += 1
      state.lastFailure = nil
      loaded.clear()
      return state.installing?.task
    }
    running?.cancel()
    try location.removeAll()
  }

  /// The copy of this model an earlier build left, which its row offers to remove.
  var olderCopy: OlderModelCopy {
    OlderModelCopy(
      find: { [location] in location.olderCopy() },
      remove: { [location] in try location.removeOlderCopy() })
  }
}
