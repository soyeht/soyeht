import Foundation
import SoyehtProtocol
import os

/// The connection's requests, usable from any actor: the wire of the connection that is open, and
/// the requests waiting on it. The main actor's `EngineClient` and the task that sends terminal
/// input (which never waits for the main actor) go out through the same one (ADR 0173).
final class RequestChannel: Sendable {
  let pending = PendingRequests()
  private let admission: RequestAdmission
  private let current = OSAllocatedUnfairLock<Wire?>(initialState: nil)
  private let dialling = OSAllocatedUnfairLock<Wire?>(initialState: nil)

  init(lineLimit: Int = ClientPolicy.capsRequestsQueued) {
    admission = RequestAdmission(lineLimit: lineLimit)
  }

  var wire: Wire? { current.withLock { $0 } }

  func attach(_ wire: Wire?) { current.withLock { $0 = wire } }

  /// The wire a connection is dialling: it is the channel's only once the engine is admitted, but
  /// an end of the connection (`stop`, a refusal) closes it all the same.
  func dial(_ wire: Wire) { dialling.withLock { $0 = wire } }

  /// The dial of `wire` is over. An earlier connection's end must not clear a newer one's dial, so
  /// only the wire that is stored is cleared.
  func endDial(of wire: Wire) { dialling.withLock { if $0 === wire { $0 = nil } } }

  /// The end of a session that dialled `wire`, attached or not.
  func close(dialled wire: Wire) {
    wire.close()
    endDial(of: wire)
  }

  func closeDialling() {
    let wire = dialling.withLock { current in
      defer { current = nil }
      return current
    }
    wire?.close()
  }

  /// How many requests wait for a free place before they go out.
  var waitingForTheEngine: Int { admission.waiting }

  /// Puts request `id` on the wire; the second argument is the completion of the write.
  typealias Transmit = @Sendable (String, @escaping @Sendable (Error?) -> Void) -> Void

  /// Sends `method` and waits for its answer. The request is registered and queued for sending at
  /// the moment of the call, in the caller's isolation: requests made one after the other reach
  /// the engine in that order, and a caller on the main actor resumes on it with the apply loop
  /// waiting its turn. Its deadline starts when it leaves the client's line for the wire, so a
  /// request that waits for a place is never timed out as the engine's fault; a line that is full
  /// (`ClientPolicy.capsRequestsQueued`) fails the request at once, unsent. A request the engine
  /// does not answer within `timeoutSeconds` fails, and closes the connection it went out on when
  /// that connection answered nothing meanwhile. `transmit` replaces the wire's write.
  func response(
    _ method: RequestMethod, _ params: JsonValue, timeoutSeconds: Double,
    delivery: ReplyDelivery = .ordered, lane: RequestLane = .normal,
    attachments: [WebHostAttachment] = [], transmit: Transmit? = nil,
    waitForTimeout: @escaping @Sendable (RequestMethod, Double) async throws -> Void =
      PendingRequests.waitForTimeout,
    isolation: isolated (any Swift.Actor)? = #isolation
  ) async throws -> EngineResponse {
    let wire = self.wire
    let id = UUID().uuidString
    let send: Transmit
    if let transmit {
      send = transmit
    } else {
      guard let wire else { throw ClientFailure.disconnected }
      let unit = try wire.unit(
        for: .object([
          "jsonrpc": .string("2.0"), "id": .string(id),
          "method": .string(method.rawValue), "params": params,
        ]), attachments: attachments)
      send = { _, done in wire.enqueue(unit, completion: done) }
    }
    let (pending, admission) = (pending, admission)
    return try await pending.response(
      id: id, method, params, timeoutSeconds: timeoutSeconds, delivery: delivery,
      release: { admission.finish(id) }, deadlineAtSend: true,
      waitForTimeout: waitForTimeout, onTimeout: { wire?.close() }, isolation: isolation,
      start: { id in
        let admitted = admission.enter(id: id, lane: lane) {
          pending.armDeadline(id)
          send(id) { error in
            if let error { pending.fail(id, error) }
          }
        }
        if !admitted { pending.fail(id, ClientFailure.requestLineFull(method.rawValue)) }
      })
  }
}
