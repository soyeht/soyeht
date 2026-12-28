import Foundation
import SoyehtProtocol

/// Why a step stopped.
enum MoveHalt: Error, Sendable {
  /// The person cancelled.
  case person
  /// An engine failed the step with an error that is not a lost connection.
  case failed(MoveMachineFailure)
}

/// How long a request is sent again.
enum MovePersist: Sendable {
  /// Until the person cancels.
  case patient
  /// Until the person cancels, or until this many milliseconds have passed since the first try.
  case within(UInt64)
  /// This many more times, and then the failure is the answer.
  case times(UInt64)
  /// Once, as a look at an engine: a failure to answer is the answer, and it does not move the time
  /// the carrier counts the engine's silence from (it starts it when none is known).
  case probe
}

/// How long to wait for an event before reading the engine's status.
private let updateWait = Duration.milliseconds(ClientPolicy.moveUpdateWaitMs)
/// How long to wait before asking an engine again that did not answer.
let moveRetryPause = Duration.milliseconds(ClientPolicy.moveRetryPauseMs)

/// One call of the carrier: the carrier, and the person's hand on this call.
struct MoveCall: Sendable {
  let carrier: MoveCarrier
  let control: MoveControl

  var source: MoveParty { carrier.source }
  var target: MoveParty { carrier.target }
  var time: any MoveTime { carrier.time }

  /// Tells the person something of this call, whichever task of it that is.
  func report(_ report: MoveReport) { carrier.report(control, report) }

  /// Sends `method` to `end` and decodes the answer, asking again while the engine is out of
  /// reach.
  func ask<T: Decodable, P: Encodable>(
    _ end: MoveEnd, _ method: RequestMethod, _ params: P, _ persist: MovePersist
  ) async -> Result<T, MoveHalt> {
    let value: JsonValue
    do { value = try JsonValue.encoded(params) } catch {
      return .failure(.failed(.malformed("the request")))
    }
    switch await send(
      end, persist, { try await carrier.party(end).machine.call(method, value) })
    {
    case .failure(let halt): return .failure(halt)
    case .success(let answer):
      do { return .success(try answer.decoded(T.self)) } catch {
        return .failure(.failed(.malformed("the answer")))
      }
    }
  }

  /// Runs `attempt` until it answers, telling the person when the engine does not.
  func send(
    _ end: MoveEnd, _ persist: MovePersist, _ attempt: () async throws -> JsonValue
  ) async -> Result<JsonValue, MoveHalt> {
    let began = time.nowMs()
    var left: UInt64?
    switch persist {
    case .patient, .within: left = nil
    case .times(let times): left = times
    case .probe: left = 0
    }
    var lost = false
    while true {
      if control.isCancelled && left == nil { return .failure(.person) }
      do {
        let value = try await attempt()
        if lost { report(.reached(end)) }
        return .success(value)
      } catch {
        let failure = moveFailure(of: error)
        guard failure.isLost else { return .failure(.failed(failure)) }
        if case .probe = persist { carrier.noteFirstFailure(end) } else { carrier.noteFailure(end) }
        if !lost {
          report(.unreachable(end))
          lost = true
        }
        if case .within(let limit) = persist,
          moveElapsed(since: began, now: time.nowMs()) >= limit
        {
          return .failure(.failed(failure))
        }
        if let remaining = left {
          if remaining == 0 { return .failure(.failed(failure)) }
          left = remaining - 1
          await time.pause(moveRetryPause)
        } else {
          let time = time
          await control.run { await time.pause(moveRetryPause) }
        }
      }
    }
  }

  /// As `ask`, and asks again while the engine answers `pane_busy`: the call waits for something the
  /// engine is finishing, as the cancel of a source that is still committing does. The wait is
  /// `x-clientPolicy.move.commitWaitMs`, and then the `pane_busy` is the answer. The person's cancel
  /// does not end it: the call is what the cancel asked for.
  func askThroughBusy<T: Decodable, P: Encodable>(
    _ end: MoveEnd, _ method: RequestMethod, _ params: P, _ persist: MovePersist
  ) async -> Result<T, MoveHalt> {
    let began = time.nowMs()
    var waiting = false
    while true {
      let answer: Result<T, MoveHalt> = await ask(end, method, params, persist)
      guard case .failure(.failed(let failure)) = answer, failure.isBusy,
        moveElapsed(since: began, now: time.nowMs()) < UInt64(ClientPolicy.moveCommitWaitMs)
      else {
        if waiting { report(.reached(end)) }
        return answer
      }
      // At every busy answer, so a reconnect that cleared the line shows it again.
      report(.waiting(end))
      waiting = true
      await time.pause(moveRetryPause)
    }
  }

  /// What `end` says of the move, or nothing when it holds no such move.
  func status(
    _ end: MoveEnd, _ moveId: String, _ persist: MovePersist
  ) async -> Result<MoveInfo?, MoveHalt> {
    let result: Result<MoveStatusResult, MoveHalt> = await ask(
      end, .moveStatus, MoveStatusParams(moveId: moveId), persist)
    switch result {
    case .success(let status):
      let found = status.moves.first { $0.moveId == moveId }
      if end == .source, let found {
        if found.state == .committed {
          carrier.noteCommitted(moveId)
        } else if found.state == .released {
          carrier.clearCommitted(moveId)
        }
      }
      return .success(found)
    case .failure(.failed(let failure)) where failure.isNotFound: return .success(nil)
    case .failure(let halt): return .failure(halt)
    }
  }

  /// Waits until `decide` accepts what `end` says of the move. An event is read as it arrives; when
  /// none comes, the engine's status is, so an event that was lost on a connection that dropped
  /// does not stop the move. If the engine answers that it no longer holds the move, the wait ends
  /// with a failure.
  func waitFor<T: Sendable>(
    _ end: MoveEnd, _ moveId: String, _ decide: @Sendable (MoveSeen) -> T?
  ) async -> Result<T, MoveHalt> {
    let machine = carrier.party(end).machine
    while true {
      if control.isCancelled { return .failure(.person) }
      while !control.isCancelled,
        let update = await control.run({
          await machine.nextUpdate(moveId: moveId, within: updateWait)
        })
      {
        if let found = decide(MoveSeen(update)) { return .success(found) }
      }
      if control.isCancelled { return .failure(.person) }
      switch await status(end, moveId, .patient) {
      case .failure(let halt): return .failure(halt)
      case .success(.some(let info)):
        if let found = decide(MoveSeen(info)) { return .success(found) }
      case .success(nil):
        return .failure(.failed(.invalid("the engine does not hold this move")))
      }
    }
  }
}
