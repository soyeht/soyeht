import SoyehtProtocol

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
