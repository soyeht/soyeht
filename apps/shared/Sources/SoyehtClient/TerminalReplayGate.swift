import Foundation
import SoyehtProtocol

/// What the replay gate asks of time: the instant it is, and a wait for a duration. The gate reads
/// no other clock, so a test that moves this one by hand decides when its timeout passes.
protocol ReplayGateClock: Sendable {
  var now: ContinuousClock.Instant { get }
  func sleep(for duration: Duration) async throws
}

struct SystemReplayGateClock: ReplayGateClock {
  var now: ContinuousClock.Instant { .now }
  func sleep(for duration: Duration) async throws { try await Task.sleep(for: duration) }
}

/// One terminal replay at a time on a connection.
///
/// A subscription from the tail makes the engine queue up to `ProtocolLimits.tailBytes` of the
/// pane's output for this connection, and a connection whose queue passes
/// `ProtocolLimits.connectionQueueBytes` is closed as a slow consumer. Subscribing every terminal
/// in a row, without waiting, put every tail in that queue together: with a handful of terminals
/// holding long output the connection closed, was made again, and closed again. Here a subscribe
/// takes its turn, and the next one is sent only after the engine's `stream.replay_done` for the
/// previous one has been read, which is when its bytes have left the engine's queue. So the replays
/// in the queue never exceed one, whatever the number of terminals, and the same holds for a
/// grid of terminals that all mount at once and for the subscribes after a reconnect.
@MainActor final class TerminalReplayGate {
  private var busy = false
  /// Moves when a connection ends, so a turn taken on the old one never frees one on the new.
  private var epoch = 0
  private var turns: [CheckedContinuation<Int?, Never>] = []
  private var waiting: (paneId: String, token: UInt64, resume: CheckedContinuation<Void, Never>)?
  private var nextToken: UInt64 = 0
  /// When the engine last sent anything of the replay being waited for.
  private var lastProgress: ContinuousClock.Instant
  /// Replays that ended before the subscriber began to wait for them.
  private var ended: Set<String> = []
  private var flights: [String: UUID] = [:]
  private let timeout: Duration
  private let clock: any ReplayGateClock

  init(
    timeout: Duration = .seconds(ClientPolicy.requestTimeoutSeconds),
    clock: any ReplayGateClock = SystemReplayGateClock()
  ) {
    self.timeout = timeout
    self.clock = clock
    lastProgress = clock.now
  }

  /// Whether no subscribe holds the turn or waits for it.
  var isIdle: Bool { !busy && turns.isEmpty }

  /// Waits for the turn. `nil` when the connection ended while waiting: the caller stops.
  func enter() async -> Int? {
    guard busy else {
      busy = true
      return epoch
    }
    return await withCheckedContinuation { turns.append($0) }
  }

  func leave(_ turn: Int) {
    guard turn == epoch else { return }
    guard !turns.isEmpty else {
      busy = false
      return
    }
    turns.removeFirst().resume(returning: epoch)
  }

  /// Called before the subscribe request goes out.
  func expectReplay(of paneId: String) { ended.remove(paneId) }

  /// Waits until the replay of `paneId` has been read, or the engine has sent nothing of it for
  /// the timeout, which must not hold the other terminals back for ever. The timeout is one of no
  /// progress (`progress`), not of total time: a replay that takes long to read because the main
  /// actor is busy is still being read, and sending the next subscribe then would queue a second
  /// tail behind it. A holder of a connection that has ended returns at once.
  func awaitReplayEnd(of paneId: String, turn: Int) async {
    guard turn == epoch else { return }
    if ended.remove(paneId) != nil { return }
    if let stale = waiting {
      waiting = nil
      stale.resume.resume()
    }
    nextToken &+= 1
    let token = nextToken
    lastProgress = clock.now
    let timer = Task { [weak self, clock] in
      while let remaining = self?.timeLeft(token) {
        guard remaining > .zero else {
          self?.stopWaiting(token)
          return
        }
        do { try await clock.sleep(for: remaining) } catch { return }  // Cancelled: it ended.
      }
    }
    await withCheckedContinuation { waiting = (paneId, token, $0) }
    timer.cancel()
  }

  /// A frame of the replay of `paneId` was read: the engine is still sending it.
  func progress(_ paneId: String) {
    if waiting?.paneId == paneId { lastProgress = clock.now }
  }

  private func timeLeft(_ token: UInt64) -> Duration? {
    guard let current = waiting, current.token == token else { return nil }
    return lastProgress + timeout - clock.now
  }

  func beginFlight(for paneId: String) -> UUID {
    let id = UUID()
    flights[paneId] = id
    return id
  }

  func isCurrentFlight(_ id: UUID, for paneId: String) -> Bool {
    flights[paneId] == id
  }

  @discardableResult
  func endFlight(_ id: UUID, for paneId: String) -> Bool {
    guard flights[paneId] == id else { return false }
    flights.removeValue(forKey: paneId)
    return true
  }

  func replayEnded(_ paneId: String) {
    guard waiting?.paneId == paneId else {
      ended.insert(paneId)
      return
    }
    cancelWait(paneId)
  }

  /// Stops waiting for `paneId`'s replay without marking a future one as already ended.
  func cancelWait(_ paneId: String) {
    guard let current = waiting, current.paneId == paneId else { return }
    waiting = nil
    current.resume.resume()
  }

  private func stopWaiting(_ token: UInt64) {
    guard let current = waiting, current.token == token else { return }
    waiting = nil
    current.resume.resume()
  }

  /// The connection ended: every subscriber waiting for a turn or a replay stops.
  func reset() {
    epoch += 1
    busy = false
    ended.removeAll()
    flights.removeAll()
    let queued = turns
    turns.removeAll()
    for turn in queued { turn.resume(returning: nil) }
    if let current = waiting {
      waiting = nil
      current.resume.resume()
    }
  }
}
