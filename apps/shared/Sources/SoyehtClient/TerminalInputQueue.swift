import Foundation
import SoyehtProtocol
import os

/// The raw input a person types into a terminal, on its way to the engine. The keys are queued
/// from the main actor with no suspension, and a task of no actor sends them: in order, in pieces
/// of `ClientPolicy.terminalInputChunkBytes`, each piece after the engine said how much of the
/// last one it took. Nothing here waits for the main actor, so keystrokes leave while the window
/// is busy (ADR 0173).
///
/// Each pane has its own line and its own task, so a pane that is waiting never holds back
/// another's keys. A piece the terminal took none of (the child is not reading and its input has
/// no room) is sent again after a wait that doubles to a ceiling, as a new request with a new
/// idempotency key, with everything typed later into that pane waiting behind it. After
/// `ClientPolicy.terminalInputStallMs` of waiting that pane's line is dropped and `failed` is told
/// the terminal is not taking input. A pane that closes ends its line at once (`cancel`). The
/// shared case is `contracts/vectors/input-retry.json`.
final class TerminalInputQueue: Sendable {
  /// What one pane has waiting. `generation` tells a task whether its line is still the pane's.
  private struct Line {
    var items: [Data] = []
    let generation: UInt64
    var task: Task<Void, Never>?
  }

  private struct State {
    var lines: [String: Line] = [:]
    var bytes = 0
    var generation: UInt64 = 0
  }

  /// Sends one piece and returns how many of its bytes the engine took.
  typealias Send = @Sendable (_ paneId: String, _ chunk: Data) async throws -> Int

  private let state = OSAllocatedUnfairLock(initialState: State())
  private let limitBytes: Int
  private let chunkBytes: Int
  private let send: Send
  private let failed: @Sendable (Error) -> Void
  private let pause: @Sendable (Duration) async throws -> Void

  /// `failed` runs when a piece cannot be sent; everything of that pane still queued is dropped
  /// with it. `pause` waits between the tries of a piece the terminal took none of (a test
  /// shortens it).
  init(
    limitBytes: Int = inputQueueBytes, chunkBytes: Int = inputChunkBytes,
    pause: @escaping @Sendable (Duration) async throws -> Void = { try await Task.sleep(for: $0) },
    send: @escaping Send, failed: @escaping @Sendable (Error) -> Void
  ) {
    self.limitBytes = limitBytes
    self.chunkBytes = chunkBytes
    self.pause = pause
    self.send = send
    self.failed = failed
  }

  /// Whether everything queued has been sent and answered.
  var isIdle: Bool { state.withLock { $0.lines.isEmpty } }

  /// Queues `data` for `paneId`. `false` when more than the limit is waiting: nothing was queued.
  func enqueue(_ data: Data, paneId: String) -> Bool {
    state.withLock { state in
      guard state.bytes + data.count <= limitBytes else { return false }
      state.bytes += data.count
      if state.lines[paneId] != nil {
        state.lines[paneId]?.items.append(data)
        return true
      }
      state.generation += 1
      let generation = state.generation
      var line = Line(items: [data], generation: generation)
      line.task = Task.detached { [self] in await drain(paneId, generation) }
      state.lines[paneId] = line
      return true
    }
  }

  /// The pane closed: what it has waiting is dropped, nothing more is sent to it, and a wait it is
  /// in ends at once. Nobody is told.
  func cancel(paneId: String) {
    let task = state.withLock { state -> Task<Void, Never>? in
      guard let line = state.lines.removeValue(forKey: paneId) else { return nil }
      state.bytes -= line.items.reduce(0) { $0 + $1.count }
      return line.task
    }
    task?.cancel()
  }

  /// What to send next for `paneId`: the first queued item, with the items right behind it added
  /// while they fit in one piece. Keys typed while a piece is on its way go together in the next
  /// one, so the wait of a key is one round trip however slow the engine is, not one per key.
  /// `nil` when the pane has nothing waiting (its line ends) or its line is not this task's.
  private func next(_ paneId: String, _ generation: UInt64) -> Data? {
    state.withLock { state in
      guard state.lines[paneId]?.generation == generation else { return nil }
      guard var line = state.lines[paneId], !line.items.isEmpty else {
        state.lines[paneId] = nil
        return nil
      }
      var data = line.items.removeFirst()
      state.bytes -= data.count
      while let following = line.items.first, data.count + following.count <= chunkBytes {
        data += following
        state.bytes -= following.count
        line.items.removeFirst()
      }
      state.lines[paneId] = line
      return data
    }
  }

  /// The waits before a piece the terminal took none of is sent again: they double from
  /// `terminalInputRetryDelaySeconds` to `terminalInputRetryCeilingSeconds` and stop once they
  /// have added up to `terminalInputStallSeconds`.
  private static func waits() -> AnyIterator<Duration> {
    var next = ClientPolicy.terminalInputRetryDelaySeconds
    var waited = 0.0
    return AnyIterator {
      guard waited < ClientPolicy.terminalInputStallSeconds else { return nil }
      let wait = next
      waited += wait
      next = min(wait * 2, ClientPolicy.terminalInputRetryCeilingSeconds)
      return .seconds(wait)
    }
  }

  private func drain(_ paneId: String, _ generation: UInt64) async {
    while let data = next(paneId, generation) {
      do {
        var offset = 0
        var waits = Self.waits()
        while offset < data.count {
          try Task.checkCancellation()
          let chunk = data.subdata(in: offset..<min(offset + chunkBytes, data.count))
          let accepted = try await send(paneId, chunk)
          guard accepted >= 0, accepted <= chunk.count else { throw ClientFailure.invalidFrame }
          if accepted == 0 {
            guard let wait = waits.next() else {
              throw ClientFailure.terminalNotTakingInput(paneId: paneId)
            }
            try await pause(wait)
            continue
          }
          offset += accepted
          waits = Self.waits()
        }
      } catch {
        // A pane that closed meanwhile has no line of this task any more: nobody is told.
        guard drop(paneId, generation) else { return }
        failed(error)
        return
      }
    }
  }

  /// Drops what the pane has waiting; false when its line is not this task's (it was cancelled).
  private func drop(_ paneId: String, _ generation: UInt64) -> Bool {
    state.withLock { state in
      guard let line = state.lines[paneId], line.generation == generation else { return false }
      state.bytes -= line.items.reduce(0) { $0 + $1.count }
      state.lines[paneId] = nil
      return true
    }
  }
}

extension TerminalInputQueue {
  /// The queue of a client: each piece is a `pane.input` request through `channel` whose answer
  /// resumes the sender at once (`ReplyDelivery.immediate`). Connection loss is retried here with
  /// the same idempotency key, as `EngineClient.mutation` does, after `isConnected` says the
  /// client is connected again; when it has not said so in 12 seconds, the input failed. An answer
  /// of 0 bytes is the queue's to retry, as a new request (a new key), and so is a pane that is not
  /// taking input.
  static func sending(
    through channel: RequestChannel, limitBytes: Int = inputQueueBytes,
    chunkBytes: Int = inputChunkBytes, isConnected: @escaping @Sendable () async -> Bool,
    pause: @escaping @Sendable (Duration) async throws -> Void = { try await Task.sleep(for: $0) },
    failed: @escaping @Sendable (Error) -> Void
  ) -> TerminalInputQueue {
    TerminalInputQueue(
      limitBytes: limitBytes, chunkBytes: chunkBytes, pause: pause,
      send: { paneId, chunk in
        let params = try JsonValue.encoded(
          PaneInputParams(
            paneId: paneId, bytes: chunk.base64EncodedString(),
            idempotencyKey: UUID().uuidString))
        for attempt in 0..<3 {
          do {
            let result = try await channel.response(
              .paneInput, params, timeoutSeconds: defaultRequestTimeout, delivery: .immediate,
              lane: .priority
            ).value
            return result["acceptedBytes"].int ?? 0
          } catch let error as ClientFailure where error.canRetry && attempt < 2 {
            var looks = 0
            while !(await isConnected()) {
              guard looks < 120 else { throw error }
              looks += 1
              try await pause(.milliseconds(100))
            }
          }
        }
        throw ClientFailure.disconnected
      },
      failed: failed)
  }
}
