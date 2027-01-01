import Foundation
import SoyehtProtocol

/// What `move.check` and `move.target.check` said of one computer the session could move to.
public enum MoveReadiness: Sendable {
  case checking
  case ready(MoveChecked)
  /// Why not, in words, with the one that says what to do first.
  case refused([String])
  /// The computer was not asked, or did not answer: it can be asked again.
  case failed
}

/// A computer the session could move to.
public struct MoveCandidate: Sendable {
  public let engineId: String
  public let name: String
  public var readiness: MoveReadiness = .checking
  /// The session's work is over the limits, which pushing the branch can lift (section 8.4).
  public var tooLarge = false
}

/// A project of the chosen computer: a workspace there that has this repository, or one that has
/// another origin and which the person may say is the same.
public struct MoveProject: Sendable {
  public let workspace: MoveWorkspace
  public let otherOrigin: Bool
}

/// What a person can do about a move that did not finish.
public enum MoveAction: Sendable, Equatable {
  /// "Try again" and "Finish".
  case finish
  /// "Cancel the move": before the commit, or bringing it back after it.
  case cancelMove
  /// "Release it here anyway": the target cannot be asked.
  case force

  /// The words of its button on the sheet and on the banner.
  public var title: String {
    switch self {
    case .finish: ClientPolicy.moveFinish
    case .cancelMove: ClientPolicy.moveCancelMove
    case .force: ClientPolicy.moveForce
    }
  }

  public var decision: MoveDecision {
    switch self {
    case .finish: .finish
    case .cancelMove: .cancel
    case .force: .force
    }
  }
}

/// How the move ended, for the sheet's last page.
public enum MoveEnded: Sendable {
  case moved(MoveArrival)
  /// An engine refused before anything left the computer. `turnRunning` says the one refusal the
  /// sheet can lift is among them: the agent's turn runs, and "Stop the turn and move" is the
  /// person's way on. `tooLarge` says the work is over the limits: "Push the branch" is the way
  /// on (section 8.4).
  case refused(lines: [String], turnRunning: Bool, tooLarge: Bool)
  /// The session is where it was; `lines` say what happened.
  case stopped(lines: [String], tryAgain: Bool)
  /// The person decides (`MoveSheetModel.paused` has what happened and what they can do). `moveId` is
  /// the move the actions name; it is not known only for a pause the sheet did not see begin.
  case paused(moveId: String?, MovePause)
}

/// What a running move waits for.
public enum MoveNotice: Sendable, Equatable {
  /// An engine does not answer; the carrier keeps asking.
  case silent(MoveEnd)
  /// An engine is finishing what the carrier asked of it (a source that is still committing).
  case waiting(MoveEnd)
}

/// What the sheet is doing.
public enum MoveStage: Sendable {
  case choosing
  /// "Push the branch" runs on the source: a visible step of its own, and not a move.
  case pushing
  /// `sent` is the bytes sent of the bytes to send; `notice` is what the person is told while an
  /// engine does not answer or is finishing what the carrier waits for.
  case moving(phase: MovePhase?, sent: (done: UInt64, total: UInt64)?, notice: MoveNotice?)
  case ended(MoveEnded)
}

/// What the carriers tell the sheet; `index` is the candidate it is about.
public enum MoveSheetUpdate: Sendable {
  case checked(index: Int, MoveCheck)
  case report(index: Int, MoveReport)
  case ended(index: Int, MoveOutcome)
  case pushed(Result<MovePushResult, MovePushFailure>)
}

/// What the sheet of "Move to..." shows and what the person has chosen on it (contract 26,
/// section 10.2), as a value that applies what the carriers tell it. The view only draws it and
/// forwards the person's choices, so every rule here runs in a test without a window.
public struct MoveSheet: Sendable {
  public let paneId: String
  /// What the words of the move call the source, whose pane this is.
  let source: String
  /// The agent's harness as the person knows it, for the refusals that name it.
  public let harness: String
  public private(set) var candidates: [MoveCandidate]
  public private(set) var chosen: Int?
  public private(set) var project: Int?
  /// "Clone it there" is chosen in place of a project of the computer (section 5.6).
  public private(set) var cloneIt = false
  /// The branch was pushed during this sheet: pushing it again would not make the move smaller.
  public private(set) var pushed = false
  public var confirmSameRepository = false
  public var stopTurn = false
  public var continueWork = false
  /// The move the last run began, as the carrier reported it.
  public private(set) var moveId: String?
  /// The choices remembered from a paused sheet that was closed before reopening from the banner.
  private var resumedChoice: MoveChoice?
  public private(set) var stage = MoveStage.choosing

  /// A sheet over the computers `(engine id, name)` the person could move `paneId` to, from the one
  /// called `source`.
  public init(
    paneId: String, source: String, harness: String,
    computers: [(engineId: String, name: String)]
  ) {
    self.paneId = paneId
    self.source = source
    self.harness = harness
    candidates = computers.map { MoveCandidate(engineId: $0.engineId, name: $0.name) }
  }

  /// The sheet over a move that is open (the banner of section 10.5 finishes it): it is already on
  /// the computer that holds the other end, and shows the progress of the call that follows.
  public init(
    paneId: String, source: String, harness: String,
    computers: [(engineId: String, name: String)], chosen: Int, moveId: String,
    choice: MoveChoice? = nil
  ) {
    self.init(paneId: paneId, source: source, harness: harness, computers: computers)
    self.chosen = candidates.indices.contains(chosen) ? chosen : nil
    self.moveId = moveId
    self.resumedChoice = choice
    begin()
  }

  public var candidate: MoveCandidate? { chosen.flatMap { candidates[safe: $0] } }

  /// What the chosen computer found, when it is ready.
  public var checked: MoveChecked? {
    if case .ready(let checked) = candidate?.readiness { checked } else { nil }
  }

  var isChoosing: Bool {
    if case .choosing = stage { true } else { false }
  }

  /// The projects of the chosen computer: those with this repository first, then the others.
  public var projects: [MoveProject] {
    guard let checked else { return [] }
    return checked.target.workspaces.map { MoveProject(workspace: $0, otherOrigin: false) }
      + checked.target.otherOrigins.map { MoveProject(workspace: $0, otherOrigin: true) }
  }

  /// The folder of `project`, its origin when different, and its trust refusal when untrusted.
  public func projectLines(_ project: MoveProject) -> [String] {
    var lines = [project.workspace.folder]
    if project.otherOrigin {
      lines.append(
        MoveWords.fill(
          ClientPolicy.moveDifferentOrigin,
          [("machine", chosenName), ("origin", project.workspace.origin ?? "")]))
    }
    if project.workspace.trust != .trusted {
      lines.append(
        MoveWords.fill(ClientPolicy.moveRefusalFolderNotTrusted, [("machine", chosenName)]))
    }
    return lines
  }

  /// Chooses a computer; its first trusted project is the choice until the person picks another.
  public mutating func choose(_ index: Int) {
    guard candidates.indices.contains(index), isChoosing else { return }
    chosen = index
    confirmSameRepository = false
    project = projects.firstIndex { $0.workspace.trust == .trusted }
    // No project of the repository there, and the computer can clone it: that is the choice.
    cloneIt = project == nil && canClone
    if let checked { continueWork = checked.summary.turnRunning }
  }

  public mutating func chooseProject(_ index: Int) {
    guard projects.indices.contains(index), isChoosing else { return }
    project = index
    cloneIt = false
    confirmSameRepository = false
  }

  /// The chosen computer has no project of the repository open and can clone it.
  public var canClone: Bool {
    guard let checked else { return false }
    return checked.target.cloneable == true && checked.target.workspaces.isEmpty
  }

  /// "Clone it there", in place of a project of the computer.
  public mutating func chooseClone() {
    guard canClone, isChoosing else { return }
    cloneIt = true
    project = nil
    confirmSameRepository = false
  }

  /// "Push the branch" is offered: a computer was refused because the work is over the limits, and
  /// the branch has not been pushed since.
  public var canPush: Bool {
    isChoosing && !pushed && candidates.contains { $0.tooLarge }
  }

  /// The person pressed "Push the branch": the sheet shows the step until the source answers.
  public mutating func beginPush() -> Bool {
    var pushable = canPush
    if case .ended(.refused(_, _, let tooLarge)) = stage, tooLarge, !pushed { pushable = true }
    if pushable { stage = .pushing }
    return pushable
  }

  /// The chosen project is of another origin, so the person must say it is the same one.
  public var needsConfirmation: Bool {
    guard let project else { return false }
    return projects[safe: project]?.otherOrigin == true
  }

  /// The agent's turn runs, so the move stops it first and the sheet says so.
  public var turnRunning: Bool { checked?.summary.turnRunning == true }

  private var chosenTrusted: Bool {
    project.flatMap { projects[safe: $0] }?.workspace.trust == .trusted
  }

  /// What the sheet says before "Move": the copy is trusted on the computer like the folder it comes
  /// from (contract 26, section 7.1). `trustWorktree` is sent only with this said.
  public var trustNotice: String? {
    guard chosenTrusted || cloneIt else { return nil }
    return MoveWords.fill(ClientPolicy.moveTrustNotice, [("machine", chosenName)])
  }

  /// Whether "Move" does something.
  public var canMove: Bool {
    isChoosing && (chosenTrusted || cloneIt) && (!needsConfirmation || confirmSameRepository)
      && (!turnRunning || stopTurn)
  }

  /// What the person chose, for the carrier; none until "Move" does something.
  public var choice: (index: Int, choice: MoveChoice)? { canMove ? made : nil }

  /// The choices for the current move, whether made on this sheet or carried from a closed one.
  public var activeChoice: MoveChoice? { made?.choice ?? resumedChoice }

  /// What the person chose for a move that has begun, with the move and the decision of a button of
  /// its last page. A sheet that is not over the move it finishes (the banner of section 10.5) has
  /// no project chosen: the carrier takes the states of the engines and asks the project of
  /// nobody.
  public func deciding(_ action: MoveAction) -> (
    index: Int, moveId: String, choice: MoveChoice, decision: MoveDecision
  )? {
    guard let index = chosen, let moveId else { return nil }
    var fallback = MoveChoice()
    fallback.paneId = paneId
    return (index, moveId, activeChoice ?? fallback, action.decision)
  }

  private var made: (index: Int, choice: MoveChoice)? {
    guard let index = chosen else { return nil }
    var choice = MoveChoice()
    choice.paneId = paneId
    if cloneIt {
      choice.cloneProject = true
    } else {
      guard let project, let found = projects[safe: project] else { return nil }
      choice.workspaceId = found.workspace.workspaceId
    }
    choice.confirmSameRepository = confirmSameRepository
    // The sheet says it (`trustNotice`) wherever a move can begin, so the answer is the person's
    // when they press "Move" (contract 26, section 7.1).
    choice.trustWorktree = trustNotice != nil
    choice.stopTurn = stopTurn
    choice.continueWork = continueWork
    return (index, choice)
  }

  /// "Try again" after an end that left the session where it was: the first page again, over the
  /// same computers, which are asked afresh (what they said is not what they say now). What the
  /// person chose about the turn and the work after the move stays.
  public mutating func tryAgain() {
    for index in candidates.indices {
      candidates[index].readiness = .checking
      candidates[index].tooLarge = false
    }
    chosen = nil
    project = nil
    cloneIt = false
    confirmSameRepository = false
    moveId = nil
    resumedChoice = nil
    stage = .choosing
  }

  /// "Try again" on a computer that did not answer or refused: those are asked again, and ready
  /// ones keep what they said.
  public mutating func checkAgain() {
    for index in candidates.indices {
      switch candidates[index].readiness {
      case .failed, .refused:
        candidates[index].readiness = .checking
        candidates[index].tooLarge = false
      case .checking, .ready: break
      }
    }
  }

  /// Whether the sheet may be closed now. A move that runs is held by this sheet's model, so it closes
  /// after "Cancel". A paused one always closes, whichever computer does not answer or has left the
  /// window (contract 26, section 10.2): closing sends nothing, and the pane shows the move again.
  public var canDismiss: Bool {
    if case .moving = stage { false } else { true }
  }

  /// "Stop the turn and move" on the page of a refusal because the turn runs: the sheet is the first
  /// page again with the switch on, and the choice it makes is what "Move" would run.
  public mutating func stopAndMove() -> (index: Int, choice: MoveChoice)? {
    guard case .ended(.refused(_, true, _)) = stage else { return nil }
    stage = .choosing
    stopTurn = true
    return choice
  }

  /// The sheet's page changes to the progress: the person pressed "Move".
  public mutating func begin() { stage = .moving(phase: nil, sent: nil, notice: nil) }

  private func names(_ index: Int) -> MoveWords.Names {
    MoveWords.Names(
      machine: candidates[safe: index]?.name ?? "", source: source, harness: harness)
  }

  private func lines(_ index: Int, _ findings: [MoveFinding]) -> [String] {
    findings.map { MoveWords.refusal($0, names(index)) }
  }

  private var chosenName: String { candidate?.name ?? "" }

  /// Takes what the carriers say.
  public mutating func apply(_ update: MoveSheetUpdate) {
    switch update {
    case .checked(let index, let answer): checkedAnswer(index, answer)
    case .report(let index, let report):
      guard index == chosen else { return }
      if case .move(let id) = report { moveId = id }
      reported(report)
    case .ended(let index, let outcome): stage = .ended(ended(index, outcome))
    case .pushed(let answer): pushedAnswer(answer)
    }
  }

  /// The source answered "Push the branch": the first page again, over computers that are asked
  /// afresh (the bundle is smaller now), or why it did not work.
  private mutating func pushedAnswer(_ answer: Result<MovePushResult, MovePushFailure>) {
    guard case .pushing = stage else { return }
    switch answer {
    case .success:
      tryAgain()
      pushed = true
    case .failure(let failure):
      let lines: [String]
      switch failure.outcome {
      case .refused(let refused): lines = self.lines(0, refused.findings)
      // A push of this pane is still running (the one whose answer was not waited for): it is not
      // a failure, and asking again soon is the way on.
      case .stopped(.failed(let kind), _) where kind == ErrorKind.pane_busy.rawValue:
        lines = [ClientPolicy.movePushBusy]
      default:
        lines = [MoveWords.fill(ClientPolicy.moveRefusalPushFailed, [("source", source)])]
      }
      stage = .ended(.stopped(lines: lines, tryAgain: true))
    }
  }

  private mutating func checkedAnswer(_ index: Int, _ answer: MoveCheck) {
    guard candidates.indices.contains(index) else { return }
    var readiness = MoveReadiness.failed
    var tooLarge = false
    switch answer {
    case .checked(let checked): readiness = .ready(checked)
    case .stopped(.refused(let refused)):
      tooLarge = refused.findings.contains { $0.reason == .too_large }
      readiness = .refused(lines(index, refused.findings))
    case .stopped: break
    }
    candidates[index].readiness = readiness
    candidates[index].tooLarge = tooLarge
    preselect()
  }

  /// Until the person picks a computer, the choice is the first of the list that is ready, once every
  /// one before it has answered: never the one that answers first, and it does not move from one
  /// computer to another under the person's hand (the `preselected` section of
  /// `contracts/vectors/move.json`).
  private mutating func preselect() {
    guard chosen == nil else { return }
    for (index, candidate) in candidates.enumerated() {
      switch candidate.readiness {
      case .checking: return
      case .ready: return choose(index)
      case .refused, .failed: continue
      }
    }
  }

  private mutating func reported(_ report: MoveReport) {
    guard case .moving(var phase, var sent, var notice) = stage else { return }
    switch report {
    case .move: break
    case .phase(let next):
      phase = next
      notice = nil
    case .sent(let done, let total): sent = (done, total)
    case .unreachable(let end): notice = .silent(end)
    case .waiting(let end): notice = .waiting(end)
    case .reached: notice = nil
    }
    stage = .moving(phase: phase, sent: sent, notice: notice)
  }

  private func ended(_ index: Int, _ outcome: MoveOutcome) -> MoveEnded {
    let names = names(index)
    switch outcome {
    case .moved(let arrival): return .moved(arrival)
    case .refused(let refused):
      return .refused(
        lines: lines(index, refused.findings),
        turnRunning: refused.findings.contains { $0.reason == .turn_running },
        tooLarge: refused.findings.contains { $0.reason == .too_large })
    case .stopped(let cause, let tryAgain):
      return .stopped(lines: Self.stoppedLines(cause, names), tryAgain: tryAgain)
    case .paused(let pause): return .paused(moveId: moveId, pause)
    }
  }

  /// The words that say which computer does not answer, while one does not.
  public var silent: String? {
    guard case .moving(let phase, _, .silent(let end)?) = stage, let chosen else { return nil }
    return MoveWords.silent(end, after: phase, names(chosen))
  }

  /// The words that say what the carrier waits for while an engine finishes: the source, or the
  /// computer the session goes to.
  public var waiting: String? {
    guard case .moving(_, _, .waiting(let end)?) = stage else { return nil }
    return end == .source
      ? MoveWords.fill(ClientPolicy.moveWaitingSource, [("source", source)])
      : MoveWords.fill(ClientPolicy.moveWaitingTarget, [("machine", chosenName)])
  }

  /// The line of the progress: "Packing the work", "Sending 12 of 40 MB", and so on. Nothing before
  /// the first phase: the agent is stopped only when the person asked for it, and the carrier says
  /// so then.
  public var progress: String? {
    guard case .moving(let phase, let sent, _) = stage, let phase else { return nil }
    if phase == .sending, let sent { return MoveWords.sending(done: sent.done, total: sent.total) }
    return MoveWords.phase(phase, machine: chosenName)
  }

  /// What happened when the session stayed where it was, and that nothing was lost. A release by
  /// force says instead that a target that had started the session still runs it.
  private static func stoppedLines(_ cause: MoveCause, _ names: MoveWords.Names) -> [String] {
    let first: String
    switch cause {
    case .forced:
      return [MoveWords.fill(ClientPolicy.moveForced, [("machine", names.machine)])]
    case .changedSinceCapture: first = reasonWords("changed_since_prepare", names)
    case .released(let reason): first = reasonWords(reason, names)
    case .cancelled: first = ClientPolicy.moveCancelled
    case .artifactHash, .failed, .notCommitted: first = ClientPolicy.moveRefusalOther
    }
    return [first, ClientPolicy.moveNothingLost]
  }

  /// The words of a reason the source gave when it released itself: a refusal of the contract, or
  /// the general sentence.
  private static func reasonWords(_ reason: String, _ names: MoveWords.Names) -> String {
    guard let known = MoveRefusal(rawValue: reason), !isUnknown(known) else {
      return ClientPolicy.moveRefusalOther
    }
    return MoveWords.refusal(MoveFinding(reason: known), names)
  }

  private static func isUnknown(_ reason: MoveRefusal) -> Bool {
    if case .unknown = reason { true } else { false }
  }

  /// What a paused sheet says and offers, by where the two ends of the move are for the window now
  /// (sections 8.3 and 10.2). With nobody to ask at the other end the move cannot be finished: what did
  /// not commit is cancelled on the source, and what did is released by force.
  func paused(_ ends: MoveEnds, now: Date) -> MovePausedPage? {
    guard case .ended(.paused(_, let pause)) = stage else { return nil }
    let (text, actions) = Self.said(pause)
    let why = MoveWords.fill(text, [("source", source), ("machine", chosenName)])
    let stays = [staysOpen(ends)].compactMap { $0 }
    if ends.reaches { return MovePausedPage(lines: [why] + stays, actions: actions) }
    switch pause {
    // The window cannot know that the other computer did not start the session.
    case .nowhere: return MovePausedPage(lines: stays, actions: [.force])
    case .tooSoon:
      let at = ends.committedAt.flatMap(UsageTimestamp.date(from:))?.timeIntervalSince1970
      let when = MoveWords.releaseIn(
        at: at, now: now.timeIntervalSince1970, source: ends.source)
      return MovePausedPage(lines: [when] + stays, actions: [.force])
    case .cancellingHere(let committed):
      return MovePausedPage(lines: [why] + stays, actions: [committed ? .force : .cancelMove])
    default: return MovePausedPage(lines: [why] + stays, actions: [.cancelMove])
    }
  }

  /// What stays open and where, for the person who closes a paused sheet: said when the source does
  /// not answer or the other end left the window. The one reading of both texts (section 10.2).
  private func staysOpen(_ ends: MoveEnds) -> String? {
    guard !ends.answers || !ends.reaches else { return nil }
    let text =
      ends.answers ? ClientPolicy.movePausedComputerGone : ClientPolicy.movePausedSourceAway
    return MoveWords.fill(text, [("source", ends.source), ("machine", chosenName)])
  }

  /// The question before a release that nobody but the source is asked about: the window cannot know
  /// whether the other computer runs the session.
  func releaseQuestion(_ ends: MoveEnds) -> String {
    MoveWords.fill(
      ClientPolicy.moveReleaseQuestion, [("machine", chosenName), ("source", ends.source)])
  }

  private static func said(_ pause: MovePause) -> (text: String, actions: [MoveAction]) {
    switch pause {
    case .copying: (ClientPolicy.movePausedCopying, [.finish, .cancelMove])
    case .nowhere: (ClientPolicy.movePausedNowhere, [.finish, .cancelMove, .force])
    case .cannotFinish: (ClientPolicy.movePausedCannotFinish, [.cancelMove])
    case .tooSoon: (ClientPolicy.moveRefusalLeaseRunning, [.force])
    case .cancelling: (ClientPolicy.movePausedCancelling, [.cancelMove])
    case .cancellingHere(let committed):
      (ClientPolicy.movePausedCancellingHere, [committed ? .force : .cancelMove])
    case .committing: (ClientPolicy.movePausedCommitting, [.cancelMove])
    }
  }
}

extension Array {
  fileprivate subscript(safe index: Int) -> Element? {
    indices.contains(index) ? self[index] : nil
  }
}
