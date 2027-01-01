import Foundation
import Network
import Testing

/// How long a test waits, in one place. The whole suite runs at once, on hosts that also build:
/// the main actor and the pool can both be busy for many seconds, so a wait is not a number of
/// polls and its deadline grows with the host load, as `soyeht_platform::testing::load_scaled`
/// does for the engine's tests.
enum TestDeadline {
  /// How long a wait may take on an idle machine before it is a hang. A passing test does not
  /// spend it: the wait ends as soon as its condition holds.
  static let quiet = Duration.seconds(60)
  /// Polls a wait gets however long they take, so time that passed while the actor was held is
  /// not the whole of its chance. What is waited for can need several hundred turns of the actor,
  /// as 25 writes one after the other do, and on an idle machine this many end before `quiet`.
  static let leastPolls = 1_000

  /// `quiet` grown with the one-minute load per core, up to six times.
  static func loadScaled(_ quiet: Duration) -> Duration {
    var load = 0.0
    let sampled = getloadavg(&load, 1) == 1
    return scaled(
      quiet, load: sampled ? load : 0, cores: ProcessInfo.processInfo.activeProcessorCount)
  }

  static func scaled(_ quiet: Duration, load: Double, cores: Int) -> Duration {
    quiet * min(6, max(1, load / Double(cores)))
  }
}

/// Polls until `condition` holds and says whether it did: false means a hang. The caller expects
/// what it waited for.
@MainActor @discardableResult func settle(
  within quiet: Duration = TestDeadline.quiet, until condition: @MainActor () -> Bool
) async -> Bool {
  let deadline = ContinuousClock.now + TestDeadline.loadScaled(quiet)
  var polls = 0
  while !condition() {
    if polls >= TestDeadline.leastPolls, ContinuousClock.now >= deadline { return false }
    polls += 1
    // A cancelled test stops waiting.
    do { try await Task.sleep(for: .milliseconds(5)) } catch { return condition() }
  }
  return true
}

/// Holds who waits until it is opened, and nobody after that.
actor HeldGate {
  private var isOpen = false
  private var waiters: [CheckedContinuation<Void, Never>] = []

  func wait() async {
    if isOpen { return }
    await withCheckedContinuation { waiters.append($0) }
  }

  func open() {
    isOpen = true
    let waiting = waiters
    waiters = []
    for waiter in waiting { waiter.resume() }
  }
}

/// Waits for `condition` and fails the test, at the caller's line, when it does not come.
@MainActor func waitUntil(
  _ condition: @MainActor () -> Bool, sourceLocation: SourceLocation = #_sourceLocation
) async throws {
  await settle(until: condition)
  try Task.checkCancellation()
  #expect(condition(), sourceLocation: sourceLocation)
}

@Test func aTestDeadlineGrowsWithTheLoadPerCoreAndStopsAtSixTimes() {
  let quiet = Duration.seconds(10)
  #expect(TestDeadline.scaled(quiet, load: 0, cores: 8) == quiet)
  #expect(TestDeadline.scaled(quiet, load: 8, cores: 8) == quiet)
  #expect(TestDeadline.scaled(quiet, load: 20, cores: 8) == .seconds(25))
  #expect(TestDeadline.scaled(quiet, load: 500, cores: 8) == .seconds(60))
}

private final class Once: @unchecked Sendable {
  private let lock = NSLock()
  private var used = false

  func first() -> Bool {
    lock.lock()
    defer { lock.unlock() }
    defer { used = true }
    return !used
  }
}

extension NWListener {
  /// Starts listening and returns the port, when the system says it is ready: a busy host takes as
  /// long as it takes. The state handler can run more than once; only the first state that settles
  /// the question answers.
  func startedPort(on queue: DispatchQueue) async throws -> UInt16 {
    try await withCheckedThrowingContinuation { continuation in
      let once = Once()
      stateUpdateHandler = { [weak self] state in
        switch state {
        case .ready:
          if once.first() { continuation.resume(returning: self?.port?.rawValue ?? 0) }
        case .failed(let error):
          if once.first() { continuation.resume(throwing: error) }
        default: break
        }
      }
      start(queue: queue)
    }
  }
}
