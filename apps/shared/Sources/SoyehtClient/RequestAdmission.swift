import Foundation
import SoyehtProtocol
import os

/// Which line a request goes out in.
enum RequestLane: Sendable {
  /// Counted: at most `ClientPolicy.capsRequestsInFlight` wait for the engine at once.
  case normal
  /// Goes out at once and is not counted: terminal input, and a request the engine is given
  /// longer than the usual wait for (it can hold its place for a long time).
  case priority
}

/// How many requests the client lets wait for the engine at once. The engine serves one
/// connection's requests one at a time, each as slowly as its wait for the Core lock, so a burst of
/// the client's own requests (a queue refresh for every pane that changed) makes whatever is sent
/// after it wait for the whole burst: a key typed behind a hundred refreshes reached the engine 25
/// seconds late. The requests over the limit wait here, in the order they were made, and a request
/// in the priority lane skips the line (ADR 0173). The line is bounded too: at
/// `ClientPolicy.capsRequestsQueued` waiting, a request that would join it is refused, so a flood
/// of the client's own requests cannot grow it without end.
///
/// `enter` runs `start`, which puts the request on the wire, in the calling context when the
/// request may go out at once, so requests made one after the other are queued for sending in that
/// order; a request that waits is started by `finish` of the one before it.
final class RequestAdmission: Sendable {
  private struct Waiter {
    let id: String
    let start: @Sendable () -> Void
  }

  /// First in, first out, without moving what is left each time the first goes.
  private struct Line {
    private var items: [Waiter] = []
    private var head = 0

    var isEmpty: Bool { head >= items.count }

    mutating func append(_ waiter: Waiter) { items.append(waiter) }

    mutating func popFirst() -> Waiter? {
      guard head < items.count else { return nil }
      defer {
        head += 1
        if head >= 1024 && head * 2 >= items.count {
          items.removeFirst(head)
          head = 0
        }
      }
      return items[head]
    }
  }

  private struct State {
    var free: Int
    var line = Line()
    /// The ids in `line` that still wait: one that leaves before its turn is dropped here and
    /// skipped when the line reaches it.
    var queued: Set<String> = []
    var holding: Set<String> = []
    /// Waiters that took a slot and are not on the wire yet, and whether a thread is starting them.
    var toStart = Line()
    var starting = false
    /// The ids in `toStart` that still go out: one finished before the thread reached it is
    /// dropped here and skipped.
    var handed: Set<String> = []

    /// Gives a place to `waiter`, which the thread that starts waiters puts on the wire.
    mutating func hand(_ waiter: Waiter) {
      holding.insert(waiter.id)
      handed.insert(waiter.id)
      toStart.append(waiter)
    }
  }

  private let state: OSAllocatedUnfairLock<State>
  private let lineLimit: Int

  init(
    _ count: Int = ClientPolicy.capsRequestsInFlight,
    lineLimit: Int = ClientPolicy.capsRequestsQueued
  ) {
    state = OSAllocatedUnfairLock(initialState: State(free: count))
    self.lineLimit = lineLimit
  }

  /// Admits request `id` to its lane. `start` is called once, now or when a slot is free. False
  /// when the line is full: the request was refused and `start` will not be called.
  @discardableResult
  func enter(id: String, lane: RequestLane, start: @escaping @Sendable () -> Void) -> Bool {
    guard lane == .normal else {
      start()
      return true
    }
    let (admitted, now) = state.withLock { state -> (Bool, Bool) in
      if state.queued.isEmpty && state.free > 0 {
        state.free -= 1
        // While a thread is starting waiters that have a place, a new request goes out behind
        // them, started by that thread: it would otherwise pass one not on the wire yet.
        if state.starting {
          state.hand(Waiter(id: id, start: start))
          return (true, false)
        }
        state.holding.insert(id)
        return (true, true)
      }
      guard state.queued.count < lineLimit else { return (false, false) }
      state.line.append(Waiter(id: id, start: start))
      state.queued.insert(id)
      return (true, false)
    }
    if now { start() }
    return admitted
  }

  /// Request `id` no longer waits for the engine (answered, failed or timed out): its slot goes to
  /// the longest waiter, or it never started and leaves the line.
  func finish(_ id: String) {
    let run = state.withLock { state -> Bool in
      if state.holding.remove(id) != nil {
        // Handed a place and finished before it went out: it does not go out.
        state.handed.remove(id)
        var handed = false
        while let next = state.line.popFirst() {
          guard state.queued.remove(next.id) != nil else { continue }
          state.hand(next)
          handed = true
          break
        }
        if !handed { state.free += 1 }
      } else {
        state.queued.remove(id)
      }
      if state.starting { return false }
      state.starting = true
      return true
    }
    if run { startHanded() }
  }

  /// Puts the handed waiters on the wire.
  private func startHanded() {
    // One thread starts them, one after the other. A start that is refused at once (the wire is
    // closed) comes back through `finish`, and must not go one level deeper for every request in
    // the line: it finds the thread running and returns.
    // One that finishes after it was taken from here and before its `start` runs still goes out:
    // the same as a deadline that passes just after a send, which the engine's answer then finds
    // nobody waiting for.
    while let next = state.withLock({ state -> Waiter? in
      while let next = state.toStart.popFirst() {
        if state.handed.remove(next.id) != nil { return next }
      }
      state.starting = false
      return nil
    }) {
      next.start()
    }
  }

  var waiting: Int { state.withLock { $0.queued.count } }
}
