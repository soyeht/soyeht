import Foundation
import os

@testable import SoyehtAvatar

/// A clock that only moves when a test moves it: a stage's loop parks in `sleep` after each
/// frame, and `wake` lets it take the next one.
final class AvatarManualClock: Clock, Sendable {
  struct Instant: InstantProtocol {
    var offset = Duration.zero
    func advanced(by duration: Duration) -> Instant { Instant(offset: offset + duration) }
    func duration(to other: Instant) -> Duration { other.offset - offset }
    static func < (a: Instant, b: Instant) -> Bool { a.offset < b.offset }
  }

  private struct State {
    var now = Instant()
    var next = 0
    var sleepers: [Int: (deadline: Instant, continuation: CheckedContinuation<Void, any Error>)] =
      [:]
    var cancelled: Set<Int> = []
  }

  private let state = OSAllocatedUnfairLock(initialState: State())

  var now: Instant { state.withLock { $0.now } }
  var minimumResolution: Duration { .zero }
  /// How many loops wait on this clock.
  var sleepers: Int { state.withLock { $0.sleepers.count } }

  func sleep(until deadline: Instant, tolerance: Duration?) async throws {
    let id = state.withLock { state -> Int in
      state.next += 1
      return state.next
    }
    try await withTaskCancellationHandler {
      try await withCheckedThrowingContinuation {
        (continuation: CheckedContinuation<Void, any Error>) in
        state.withLock { state in
          if state.cancelled.remove(id) != nil {
            continuation.resume(throwing: CancellationError())
          } else {
            state.sleepers[id] = (deadline, continuation)
          }
        }
      }
    } onCancel: {
      state.withLock { state in
        if let sleeper = state.sleepers.removeValue(forKey: id) {
          sleeper.continuation.resume(throwing: CancellationError())
        } else {
          state.cancelled.insert(id)
        }
      }
    }
  }

  /// Moves the time on by `duration`, and no sleeper is woken.
  func pass(_ duration: Duration) {
    state.withLock { $0.now = $0.now.advanced(by: duration) }
  }

  /// Moves the time to the first deadline and wakes its sleeper.
  func wake() {
    let woken = state.withLock { state -> CheckedContinuation<Void, any Error>? in
      guard let first = state.sleepers.min(by: { $0.value.deadline < $1.value.deadline }) else {
        return nil
      }
      state.sleepers[first.key] = nil
      state.now = max(state.now, first.value.deadline)
      return first.value.continuation
    }
    woken?.resume()
  }
}
