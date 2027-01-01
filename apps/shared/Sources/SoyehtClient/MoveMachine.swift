import Foundation
import SoyehtProtocol
import os

/// Which engine of a move.
public enum MoveEnd: Int, Sendable {
  case source = 0
  case target = 1

  /// The same end as the protocol names it.
  public var side: MoveSide { self == .source ? .source : .target }
}

/// How a call to an engine failed, in the three ways the carrier tells apart (contract 26, section
/// 8.3): the connection (which the carrier waits out and asks again), the engine's own refusal (an
/// `RpcError`, which may carry the reason and the side of the contract), and an answer or a part
/// that cannot be used.
public enum MoveMachineFailure: Error, Sendable {
  /// The connection dropped, the call timed out or the line was busy: the same request is sent
  /// again.
  case lost
  /// The engine answered with an error.
  case remote(RpcError)
  /// A part that did not come across whole: it is asked for again.
  case invalid(String)
  /// An answer this build cannot read.
  case malformed(String)

  /// What the failure says of itself, for a person's log and a vector: the protocol's kind of an
  /// engine's refusal, else the class of the failure.
  var kind: String {
    switch self {
    case .lost: "disconnected"
    case .remote(let error): error.data.kind.rawValue
    case .invalid: "invalid"
    case .malformed: "malformed"
    }
  }

  var isLost: Bool {
    if case .lost = self { return true }
    return false
  }

  /// Whether the engine answers that the pane is busy: a source that is still `committing` does,
  /// to a cancel, until the commit ends.
  var isBusy: Bool {
    if case .remote(let error) = self { return error.data.kind == .pane_busy }
    return false
  }

  /// Whether the engine says it holds no such move.
  var isNotFound: Bool {
    if case .remote(let error) = self { return error.data.kind == .not_found }
    return false
  }

  /// Whether the engine rejected the request parameters (for example, a part after `received`).
  var isInvalidParams: Bool {
    if case .remote(let error) = self { return error.data.kind == .invalid_params }
    return false
  }
}

/// One engine, as the client holds it: a connection that answers requests, and the durable
/// `move.updated` events it has pushed (contract 22). Every method may fail with a lost connection
/// ([`MoveMachineFailure.lost`]), which the carrier waits out and tries again.
public protocol MoveMachine: Sendable {
  /// Sends the request and waits for its result.
  func call(_ method: RequestMethod, _ params: JsonValue) async throws -> JsonValue
  /// As `call`, for a request that names an attachment (`move.part.put`) whose bytes are `bytes`.
  func upload(_ method: RequestMethod, _ params: JsonValue, bytes: Data) async throws -> JsonValue
  /// As `call`, for a request whose answer carries an attachment (`move.part.get`).
  func download(_ method: RequestMethod, _ params: JsonValue) async throws -> (JsonValue, Data)
  /// The `capabilities` of the engine, as it last listed them; none while it has not answered.
  var capabilities: [String]? { get async }
  /// The next `move.updated` of `moveId` this connection has received and the carrier has not
  /// read, waiting up to `within`.
  func nextUpdate(moveId: String, within: Duration) async -> MoveUpdatedEvent?
  /// The manifest of the last `prepared` this connection saw for `moveId`: what a carrier that
  /// takes up a move needs to send it, until `move.status` holds it.
  func preparedManifest(moveId: String) -> MoveManifest?
}

/// The time the carrier tells and waits by.
public protocol MoveTime: Sendable {
  /// Milliseconds on a clock that only moves forward.
  func nowMs() -> UInt64
  /// Waits.
  func pause(_ duration: Duration) async
  /// A new `moveId`, which names the move on both engines.
  func newId() -> String
}

/// The person's hand on one call of the carrier: "Cancel", at any time.
///
/// A `MoveControl` belongs to one call (`run`, or one `finish`): `cancel` is for good, and every
/// wait of the call that has no end of its own reads it. To go on after a cancel (Finish, Try
/// again, Cancel the move, Force), pass a new `MoveControl` to the next call. The carrier is what
/// outlives them.
public final class MoveControl: Sendable {
  private struct State {
    var cancelled = false
    var nextHook: UInt64 = 0
    var hooks: [UInt64: @Sendable () -> Void] = [:]
  }
  private let state = OSAllocatedUnfairLock(initialState: State())
  /// Which call of its caller this is, when the caller numbers them: what a report says, so a
  /// task the call starts tells it as the call's own.
  public let number: UInt64?

  public init(number: UInt64? = nil) { self.number = number }

  public func cancel() {
    let hooks = state.withLock { state -> [@Sendable () -> Void] in
      guard !state.cancelled else { return [] }
      state.cancelled = true
      let current = Array(state.hooks.values)
      state.hooks.removeAll()
      return current
    }
    for hook in hooks { hook() }
  }

  var isCancelled: Bool { state.withLock { $0.cancelled } }

  /// Runs `work` in a child task that is cancelled when this control is cancelled.
  func run<T: Sendable>(_ work: @escaping @Sendable () async -> T) async -> T {
    let task = Task { await work() }
    let id: UInt64? = state.withLock { state in
      if state.cancelled { return nil }
      state.nextHook += 1
      let id = state.nextHook
      state.hooks[id] = { task.cancel() }
      return id
    }
    guard let id else {
      task.cancel()
      return await task.value
    }
    defer { _ = state.withLock { $0.hooks.removeValue(forKey: id) } }
    return await withTaskCancellationHandler {
      await task.value
    } onCancel: {
      task.cancel()
    }
  }
}

/// One end of a move: the engine, and who the carrier says it is to the other end (contract 26,
/// section 9.2: the `peer` of `move.prepare` and `move.receive`; each engine takes it as a claim).
public struct MoveParty: Sendable {
  public var machine: any MoveMachine
  public var peer: MovePeer

  public init(machine: any MoveMachine, peer: MovePeer) {
    self.machine = machine
    self.peer = peer
  }
}

/// The `move.updated` events a connection received, for [`MoveMachine.nextUpdate`] and
/// [`MoveMachine.preparedManifest`] to answer from. The connection feeds it from the notifications
/// it already routes.
public final class MoveInbox: Sendable {
  /// The most updates held before the oldest is dropped: a move produces a handful.
  static let heldUpdates = 64
  /// The most manifests kept: one for each move the engines can have open at once, and some more.
  static let heldManifests = 8

  private struct Waiter {
    let id: UInt64
    let moveId: String
    let continuation: CheckedContinuation<MoveUpdatedEvent?, Never>
  }

  private struct Held {
    var unread: [MoveUpdatedEvent] = []
    var manifests: [(moveId: String, manifest: MoveManifest)] = []
    var waiters: [Waiter] = []
    var pending: Set<UInt64> = []
    var nextWaiter: UInt64 = 0
  }

  private let held = OSAllocatedUnfairLock(initialState: Held())

  public init() {}

  /// Keeps `params` when `name` is `move.updated` and they read as one.
  public func accept(_ name: EventName, _ params: JsonValue) {
    guard name == .moveUpdated else { return }
    let update: MoveUpdatedEvent
    do {
      update = try params.decoded(MoveUpdatedEvent.self)
    } catch {
      // An event this build cannot read is not one it can act on; the carrier asks the engine.
      return
    }
    let woken: (CheckedContinuation<MoveUpdatedEvent?, Never>, MoveUpdatedEvent)? =
      held.withLock { held in
        if update.state == .prepared, let manifest = update.manifest {
          held.manifests.removeAll { $0.moveId == update.moveId }
          held.manifests.append((update.moveId, manifest))
          if held.manifests.count > Self.heldManifests { held.manifests.removeFirst() }
        }
        if let at = held.waiters.firstIndex(where: { $0.moveId == update.moveId }),
          !held.unread.contains(where: { $0.moveId == update.moveId })
        {
          return (held.waiters.remove(at: at).continuation, update)
        }
        held.unread.append(update)
        while held.unread.count > Self.heldUpdates { held.unread.removeFirst() }
        return nil
      }
    woken?.0.resume(returning: woken?.1)
  }

  /// The calls parked in `next` now: what a test waits for before it sends the update that wakes one.
  var waitingCount: Int { held.withLock { $0.waiters.count } }

  /// The oldest unread update of `moveId`, waiting up to `within` for one.
  public func next(moveId: String, within: Duration) async -> MoveUpdatedEvent? {
    if let found = take(moveId) { return found }
    if within <= .zero || Task.isCancelled { return nil }
    let id = held.withLock { held -> UInt64 in
      held.nextWaiter += 1
      held.pending.insert(held.nextWaiter)
      return held.nextWaiter
    }
    return await withTaskCancellationHandler {
      await withCheckedContinuation { continuation in
        let parked: (Bool, MoveUpdatedEvent?) = held.withLock { held in
          guard held.pending.remove(id) != nil else { return (false, nil) }
          // An update may have arrived since the first look.
          if let at = held.unread.firstIndex(where: { $0.moveId == moveId }) {
            return (false, held.unread.remove(at: at))
          }
          held.waiters.append(Waiter(id: id, moveId: moveId, continuation: continuation))
          return (true, nil)
        }
        guard parked.0 else {
          continuation.resume(returning: parked.1)
          return
        }
        Task {
          // ignored: a cancelled wait only ends sooner
          try? await Task.sleep(for: within)
          self.cancelWaiter(id)
        }
      }
    } onCancel: {
      self.cancelWaiter(id)
    }
  }

  private func cancelWaiter(_ id: UInt64) {
    let waiter = held.withLock { held -> Waiter? in
      held.pending.remove(id)
      guard let at = held.waiters.firstIndex(where: { $0.id == id }) else { return nil }
      return held.waiters.remove(at: at)
    }
    waiter?.continuation.resume(returning: nil)
  }

  private func take(_ moveId: String) -> MoveUpdatedEvent? {
    held.withLock { held in
      guard let at = held.unread.firstIndex(where: { $0.moveId == moveId }) else { return nil }
      return held.unread.remove(at: at)
    }
  }

  /// The manifest of the last `prepared` seen for `moveId`.
  public func manifest(moveId: String) -> MoveManifest? {
    held.withLock { $0.manifests.first { $0.moveId == moveId }?.manifest }
  }
}
