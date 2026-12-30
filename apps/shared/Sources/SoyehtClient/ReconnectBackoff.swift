import SoyehtProtocol

/// The time the waits between dials are measured in; a test holds it.
struct RestClock: Sendable {
  var now: @Sendable () -> ContinuousClock.Instant = { ContinuousClock.now }
  var sleep: @Sendable (Duration) async throws -> Void = { try await Task.sleep(for: $0) }
}

/// What a client holds of the wakes it was told of (contract 22, section 8).
struct WakeState {
  /// The shortest time between two dials that wakes force: a path that keeps changing would
  /// otherwise dial, and launch `ssh`, at every change.
  static let dialFloor: Duration = .milliseconds(ClientPolicy.wakeDialFloorMs)

  /// A wake that no dial has answered yet.
  var requested = false
  /// The person pressed "Try again" and no dial has answered it yet.
  var pressed = false
  /// The live route is being asked whether it still answers.
  var probing = false
  var clock = RestClock()
  private var forced: ContinuousClock.Instant?
  private var restTask: Task<Void, any Error>?

  /// Whether a wake or a press may dial now. A wake that comes before the floor is over waits
  /// for it; the person's press does not.
  mutating func takeForcedDial() -> Bool {
    guard requested || pressed else { return false }
    let now = clock.now()
    if !pressed, let forced, forced.duration(to: now) < Self.dialFloor { return false }
    (requested, pressed, forced) = (false, false, now)
    return true
  }

  /// The earliest instant a pending wake may dial before `end`, or `end` itself.
  func wakeDeadline(before end: ContinuousClock.Instant) -> ContinuousClock.Instant {
    guard requested, let forced else { return end }
    return min(end, forced.advanced(by: Self.dialFloor))
  }

  mutating func requestWake() {
    guard !requested else { return }
    requested = true
    restTask?.cancel()
  }

  mutating func pressRetry() {
    pressed = true
    restTask?.cancel()
  }

  mutating func sleep(for duration: Duration) -> Task<Void, any Error> {
    let sleep = clock.sleep
    let task = Task { try await sleep(duration) }
    restTask = task
    return task
  }

  mutating func clearRest(_ task: Task<Void, any Error>) {
    if restTask == task { restTask = nil }
  }
}

/// How long the client waits before it connects to the engine again. A refusal that repeats
/// is not retried every second forever: the wait doubles up to a ceiling, and a connection
/// that was established starts it over.
struct ReconnectBackoff: Equatable, Sendable {
  static let first: Duration = .milliseconds(ClientPolicy.reconnectDelayMs)
  static let ceiling: Duration = .milliseconds(ClientPolicy.reconnectCeilingMs)

  private var delay = Self.first

  /// The wait before the next attempt; the one after it is twice as long, up to the ceiling.
  mutating func next() -> Duration {
    defer { delay = min(delay * 2, Self.ceiling) }
    return delay
  }

  mutating func reset() { delay = Self.first }

  /// The client's system woke or its network path changed (contract 22, section 8): a route that
  /// is waiting is dialled at once and its waits start over, whatever wait it was in.
  mutating func wake() -> Duration {
    reset()
    return .zero
  }

  /// A route that is live is asked this one cheap request and given this long to answer. An answer
  /// leaves it alone; no answer ends it and dials it at once, with `wake()`'s waits after.
  static let liveProbe: (method: RequestMethod, deadline: Duration) = (
    .engineStatus, .milliseconds(ClientPolicy.machineProbeMs)
  )
}
