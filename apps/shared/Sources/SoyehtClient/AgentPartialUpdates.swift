import Foundation
import SoyehtProtocol

/// The partial updates of streamed replies waiting for the next display frame. Each one carries
/// the whole text so far, so only the newest of a message matters: the others are dropped
/// unseen. A reply that streams faster than the screen redraws then costs one transcript write
/// and one layout per frame, however many updates arrive, and a slow frame cannot queue a layout
/// per update behind it.
struct AgentPartialUpdates {
  struct Update {
    let paneId: String
    let message: TranscriptMessage
  }

  private struct Key: Hashable {
    let paneId: String
    let localId: String
  }

  private var latest: [Key: Update] = [:]
  private var order: [Key] = []
  /// How many updates were dropped because a newer one of the same message replaced them.
  private(set) var superseded = 0
  /// How many updates were offered in all, kept or dropped.
  private(set) var offered = 0

  var isEmpty: Bool { latest.isEmpty }

  /// Replies and thoughts that are still arriving. Everything else (a finished message, a tool
  /// call, a plan) is applied at once, after the partials that came before it.
  static func isPartial(_ message: TranscriptMessage) -> Bool {
    guard !message.complete else { return false }
    return message.kind == .message || message.kind == .thought
  }

  /// The same rule for an update still on the wire, read from its `kind` and `complete` alone.
  static func isPartial(wire params: JsonValue) -> Bool {
    guard params["complete"] == .bool(false), let kind = params["kind"].string else { return false }
    return kind == AgentMessageUpdateKind.agent_message_chunk.rawValue
      || kind == AgentThoughtUpdateKind.agent_thought_chunk.rawValue
  }

  /// Keeps `message` for the next frame; returns whether it is the first one waiting, which is
  /// when the caller starts the frame timer.
  mutating func offer(paneId: String, _ message: TranscriptMessage) -> Bool {
    let key = Key(paneId: paneId, localId: message.localId)
    offered += 1
    let first = latest.isEmpty
    if latest.updateValue(Update(paneId: paneId, message: message), forKey: key) == nil {
      order.append(key)
    } else {
      superseded += 1
    }
    return first
  }

  /// The newest update of each message, in the order the messages were first offered.
  mutating func drain() -> [Update] {
    defer {
      latest.removeAll(keepingCapacity: true)
      order.removeAll(keepingCapacity: true)
    }
    return order.compactMap { latest[$0] }
  }
}

/// How far apart the frames of streamed text are, by what they cost. A frame is the display's
/// (`ClientPolicy.agentPartialFlushMs`) while the window draws a reply in less than a share of the
/// main thread; when a frame costs more (a long reply, a heavy transcript) the frames spread so
/// the streaming never takes more than `defaultShare` of it, and the person's typing, scrolling and
/// the other panes keep the rest. Each update carries the whole text so far, so a later frame
/// loses nothing: the text is only a little behind.
struct AgentFramePacer {
  /// The most of the main thread that the frames of a stream may take, as a fraction of 1.
  static let defaultShare = 0.25
  /// The longest a frame is held back, so a stream still moves four times a second.
  static let longestPeriod: Double = 0.25

  private let share: Double
  private var lastWall: Double?
  private var lastCPU = 0.0
  private var cost = 0.0

  init(share: Double = defaultShare) {
    self.share = share
  }

  /// Notes a frame delivered at `wall` (seconds on any steady clock) when the main thread had
  /// used `cpu` seconds in all. What the main thread did since the frame before it, whatever it
  /// was, is what this frame's drawing and the others' cost together.
  mutating func delivered(wall: Double, cpu: Double) {
    defer {
      lastWall = wall
      lastCPU = cpu
    }
    guard let lastWall else { return }
    if wall - lastWall > 2 * Self.longestPeriod {
      cost = 0  // A pause in the stream: what came before says nothing about the next frames.
      return
    }
    cost = (cost + max(0, cpu - lastCPU)) / 2
  }

  /// How long after `wall` the frame that follows may go, given the one that was last delivered.
  func wait(wall: Double) -> Duration {
    let frame = ClientPolicy.agentPartialFlushSeconds
    let period = min(max(cost / share, frame), Self.longestPeriod)
    let since = lastWall.map { max(0, wall - $0) } ?? period
    return .seconds(max(frame, period - since))
  }
}

/// Applies partial updates once per display frame, on the main actor, and fewer when frames cost
/// more than the stream may take (`AgentFramePacer`).
@MainActor final class AgentPartialFlusher {
  private var updates = AgentPartialUpdates()
  private var pacer: AgentFramePacer
  private var timer: Task<Void, Never>?
  private weak var client: EngineClient?
  /// How many times a batch was delivered.
  private(set) var deliveries = 0
  /// Seconds on a steady clock and the main thread's CPU seconds; the tests supply their own.
  private let now: () -> (wall: Double, cpu: Double)

  init(
    _ client: EngineClient, share: Double = AgentFramePacer.defaultShare,
    now: @escaping () -> (wall: Double, cpu: Double) = mainClock
  ) {
    self.client = client
    self.now = now
    pacer = AgentFramePacer(share: share)
  }

  /// The main thread's own clocks: this is read on it only (`AgentPartialFlusher` is main-actor).
  nonisolated static func mainClock() -> (wall: Double, cpu: Double) {
    (
      Double(clock_gettime_nsec_np(CLOCK_UPTIME_RAW)) / 1e9,
      Double(clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID)) / 1e9
    )
  }

  var superseded: Int { updates.superseded }
  var offered: Int { updates.offered }

  func offer(paneId: String, _ message: TranscriptMessage) {
    guard updates.offer(paneId: paneId, message) else { return }
    let wait = pacer.wait(wall: now().wall)
    timer = Task { @MainActor [weak self] in
      do {
        try await Task.sleep(for: wait)
      } catch { return }  // Cancelled by a flush that already delivered the batch.
      self?.flush()
    }
  }

  /// Delivers what is waiting now. Called before anything that must see the transcript as the
  /// engine left it: a later event, a transcript page, a closed pane.
  func flush() {
    timer?.cancel()
    timer = nil
    let batch = updates.drain()
    guard !batch.isEmpty else { return }
    deliveries += 1
    let clock = now()
    pacer.delivered(wall: clock.wall, cpu: clock.cpu)
    client?.applyPartialUpdates(batch)
  }
}
