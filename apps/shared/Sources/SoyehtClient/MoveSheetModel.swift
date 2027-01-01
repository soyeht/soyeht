import Foundation
import Observation
import SoyehtProtocol
import os

/// A computer the session could move to: who it is, and the handle of its engine.
public struct MoveComputer: Sendable {
  public let engineId: String
  public let name: String
  public let party: MoveParty
  /// Whether its engine offers `session-move`; none while it has not answered.
  public let offersMove: Bool?

  public init(engineId: String, name: String, party: MoveParty, offersMove: Bool?) {
    self.engineId = engineId
    self.name = name
    self.party = party
    self.offersMove = offersMove
  }
}

/// The time a move is carried by: the clock that only moves forward, the wait, and a new id.
public struct MoveSystemTime: MoveTime {
  public init() {}

  public func nowMs() -> UInt64 {
    DispatchTime.now().uptimeNanoseconds / 1_000_000
  }

  public func pause(_ duration: Duration) async {
    // ignored: a cancelled wait only ends sooner, the carrier reads the cancel from its control
    try? await Task.sleep(for: duration)
  }

  public func newId() -> String { UUID().uuidString.lowercased() }
}

/// What a carrier told the sheet; `round` is the check an answer belongs to, for an answer of a check.
struct MoveTold: Sendable {
  let update: MoveSheetUpdate
  let round: Int?

  init(_ update: MoveSheetUpdate, round: Int? = nil) {
    self.update = update
    self.round = round
  }
}

/// The calls of the carriers, **one of them the person's at a time** (contract 26, section 10.5): a
/// new call cancels the one before it, so a force can be asked while a run waits for the target,
/// and the run ends rather than waiting for ever. A call that ended because a later one began says
/// nothing to the sheet, and the person's "Cancel" always reaches the call that is current.
final class MoveCalls: Sendable {
  private struct State {
    var number: UInt64 = 0
    var control: MoveControl?
  }
  private let state = OSAllocatedUnfairLock(initialState: State())

  /// Starts a call: the one before it is cancelled, and the new one has the control a cancel of the
  /// person reaches.
  func begin() -> MoveControl {
    state.withLock { state in
      state.number += 1
      let control = MoveControl(number: state.number)
      state.control?.cancel()
      state.control = control
      return control
    }
  }

  func cancelCurrent() { state.withLock { $0.control?.cancel() } }

  /// Whether `control` is the call that is the person's now; a control with no number (a task that
  /// is not a call's) is always heard.
  func isCurrent(_ control: MoveControl) -> Bool {
    state.withLock { state in
      guard let number = control.number else { return true }
      return number == state.number
    }
  }
}

/// A move as the sheet runs it (contract 26, section 10.2): the carriers of every computer the
/// session could move to, the sheet they tell, and the person's choices as methods. The carrier of
/// a move lives as long as the sheet or the banner of that move is open; a call is cancelled by its
/// control and never by its task, so what it undoes still runs.
@MainActor @Observable
public final class MoveSheetModel {
  public private(set) var sheet: MoveSheet
  @ObservationIgnored private let carriers: [MoveCarrier]
  @ObservationIgnored private let source: MoveParty
  @ObservationIgnored private let calls = MoveCalls()
  /// The check of each computer that is the one the sheet waits for.
  @ObservationIgnored private var checkRounds: [Int]
  @ObservationIgnored private let updates: AsyncStream<MoveTold>.Continuation
  @ObservationIgnored private var consumer: Task<Void, Never>?
  /// Where the ends of a move to an engine are for the window, as they are when it is asked.
  @ObservationIgnored private let ends: @MainActor (String) -> MoveEnds
  /// The person is asked whether to release the session with nobody to say that it does not run on
  /// the other computer.
  private var asksRelease = false

  /// A sheet over `source`, which this window calls `here`, and the computers the person could move
  /// the pane to; `open` is the
  /// computer (by its place in `computers`) and the id of a move that is already open, which the
  /// banner of section 10.5 finishes.
  public init(
    paneId: String, here: String, harness: String, source: MoveParty, computers: [MoveComputer],
    open: (index: Int, moveId: String)? = nil, choice: MoveChoice? = nil, committed: Bool = false,
    ends: @escaping @MainActor (String) -> MoveEnds = { _ in MoveEnds() },
    time: any MoveTime = MoveSystemTime()
  ) {
    self.ends = ends
    let named = computers.map { (engineId: $0.engineId, name: $0.name) }
    sheet =
      open.map {
        MoveSheet(
          paneId: paneId, source: here, harness: harness, computers: named, chosen: $0.index,
          moveId: $0.moveId, choice: choice)
      } ?? MoveSheet(paneId: paneId, source: here, harness: harness, computers: named)
    self.source = source
    checkRounds = Array(repeating: 0, count: computers.count)
    let (stream, continuation) = AsyncStream.makeStream(of: MoveTold.self)
    updates = continuation
    let calls = self.calls
    carriers = computers.enumerated().map { index, computer in
      MoveCarrier(source: source, target: computer.party, time: time) { control, report in
        // A report of a call that a later one replaced is not the sheet's to show.
        if calls.isCurrent(control) { continuation.yield(MoveTold(.report(index: index, report))) }
      }
    }
    if committed, let open, carriers.indices.contains(open.index) {
      carriers[open.index].noteCommitted(open.moveId)
    }
    consumer = Task { [weak self] in
      for await told in stream {
        guard let self else { return }
        // An answer of a check that a later one replaced (before a push, say) is not the sheet's.
        if case .checked(let index, _) = told.update, let round = told.round,
          self.checkRounds[index] != round
        {
          continue
        }
        let update = told.update
        self.sheet.apply(update)
        // A push made the bundle smaller: the first page asks every computer again.
        if case .pushed(.success) = update, self.sheet.isChoosing { self.check() }
      }
    }
  }

  isolated deinit {
    consumer?.cancel()
    updates.finish()
  }

  /// Asks the computers that are not known yet whether the pane can move to them (step 1 of
  /// section 10.1).
  public func check() { check(rows: carriers.indices) }

  /// Asks `rows` that are not known yet. A row that is not asked again keeps the answer it waits
  /// for: only a row that is asked starts a new round, and so drops what an earlier ask would say.
  private func check<Rows: Sequence<Int>>(rows: Rows) {
    // A sheet over a move that is open has nothing to ask the computers.
    guard sheet.isChoosing else { return }
    let paneId = sheet.paneId
    for index in rows {
      guard case .checking = sheet.candidates[index].readiness else { continue }
      let carrier = carriers[index]
      let updates = updates
      checkRounds[index] += 1
      let round = checkRounds[index]
      Task.detached {
        let answer = await carrier.check(paneId: paneId)
        updates.yield(MoveTold(.checked(index: index, answer), round: round))
      }
    }
  }

  /// "Try again" on a computer that did not answer or refused: those are asked again; a slow one
  /// keeps the ask in flight and ready ones keep their answer.
  public func checkAgain() {
    let recheck = sheet.candidates.indices.filter {
      switch sheet.candidates[$0].readiness {
      case .failed, .refused: true
      case .checking, .ready: false
      }
    }
    sheet.checkAgain()
    check(rows: recheck)
  }

  private var endsNow: MoveEnds { sheet.candidate.map { ends($0.engineId) } ?? MoveEnds() }

  /// What a paused sheet says and offers now.
  public var paused: MovePausedPage? { sheet.paused(endsNow, now: Date()) }

  /// The question the sheet asks in place of its page before a release nobody but the source is asked
  /// about. Any answer but `.force` closes the sheet and leaves the move as it is.
  public var releaseQuestion: String? {
    guard asksRelease, case .ended(.paused) = sheet.stage else { return nil }
    let ends = endsNow
    return ends.reaches ? nil : sheet.releaseQuestion(ends)
  }

  /// The question left the screen: the next "Release it here anyway" asks again.
  func forgetRelease() { asksRelease = false }

  /// Opens on the question of a release: the record's "Release it here anyway". Nothing is sent.
  func askRelease() {
    sheet.apply(.ended(index: sheet.chosen ?? 0, .paused(.nowhere)))
    asksRelease = true
  }

  public func choose(_ index: Int) { sheet.choose(index) }
  public func chooseProject(_ index: Int) { sheet.chooseProject(index) }
  public func chooseClone() { sheet.chooseClone() }

  public func setConfirmSameRepository(_ on: Bool) { sheet.confirmSameRepository = on }
  public func setStopTurn(_ on: Bool) { sheet.stopTurn = on }
  public func setContinueWork(_ on: Bool) { sheet.continueWork = on }

  /// "Move": steps 3 to 8 for a new move to the chosen computer.
  public func move() {
    guard let made = sheet.choice else { return }
    sheet.begin()
    run(made.index, made.choice)
  }

  /// "Stop the turn and move", on the page of a refusal because the turn runs.
  public func stopAndMove() {
    guard let made = sheet.stopAndMove() else { return }
    sheet.begin()
    run(made.index, made.choice)
  }

  private func run(_ index: Int, _ choice: MoveChoice) {
    guard carriers.indices.contains(index) else { return }
    let carrier = carriers[index]
    let control = calls.begin()
    let (calls, updates) = (calls, updates)
    Task.detached {
      let outcome = await carrier.run(control, choice)
      if calls.isCurrent(control) { updates.yield(MoveTold(.ended(index: index, outcome))) }
    }
  }

  /// What the person chose for a move that is open: Try again, Finish, Cancel the move, or Release
  /// it here anyway (section 10.5). With nobody to ask at the other end only the source is, and a
  /// release is done at a second press, after `releaseQuestion`.
  public func decide(_ action: MoveAction) {
    let alone = !endsNow.reaches
    if alone, action == .force, !asksRelease {
      asksRelease = true
      return
    }
    asksRelease = false
    guard let made = sheet.deciding(action), carriers.indices.contains(made.index) else { return }
    sheet.begin()
    let carrier = carriers[made.index]
    let control = calls.begin()
    let (calls, updates) = (calls, updates)
    Task.detached {
      let outcome = await carrier.finish(
        control, moveId: made.moveId, choice: made.choice,
        decision: alone ? made.decision.alone : made.decision)
      if calls.isCurrent(control) { updates.yield(MoveTold(.ended(index: made.index, outcome))) }
    }
  }

  /// "Push the branch": the source pushes the pane's branch to its origin.
  public func push() {
    guard sheet.beginPush(), let carrier = carriers.first else { return }
    let paneId = sheet.paneId
    let updates = updates
    Task.detached {
      updates.yield(MoveTold(.pushed(await carrier.push(paneId: paneId))))
    }
  }

  /// "Try again" after an end that left the session where it was: asks every computer afresh.
  public func tryAgain() {
    sheet.tryAgain()
    check()
  }

  /// The person's "Cancel" of the call that runs.
  public func cancel() { calls.cancelCurrent() }
}
