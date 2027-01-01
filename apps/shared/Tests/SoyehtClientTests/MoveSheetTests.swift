import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// What the sheet of "Move to…" shows and does, with no window: the cases of `sheet/tests.rs` of
/// the Windows and Linux app.

private func workspace(
  _ id: String, origin: String? = nil, trust: ProjectTrust = .trusted
) -> MoveWorkspace {
  MoveWorkspace(
    workspaceId: id, name: id, folder: "/work/\(id)", trust: trust, harness: .ready,
    origin: origin)
}

private func checked(
  turnRunning: Bool = false, projects: [String] = ["one"], others: [String] = ["two"],
  cloneable: Bool? = nil
) -> MoveChecked {
  let summary = MoveSummary(
    branch: "feat/x", head: "abc", repoKey: "host/a/b", origin: "https://host/a/b",
    changedFiles: 3, newFiles: 1,
    leftBehind: MoveLeftBehind(
      ignored: 0, large: MoveFileList(names: [], count: 0),
      secret: MoveFileList(names: [], count: 0)),
    estimatedBytes: "2048", harness: "claude", turnRunning: turnRunning, nativeLikely: true)
  let target = MoveTargetCheckResult(
    ready: true, refusals: [], workspaces: projects.map { workspace($0) },
    otherOrigins: others.map { workspace($0, origin: "https://fork.example/\($0)") },
    cloneable: cloneable)
  return MoveChecked(summary: summary, warnings: [], target: target)
}

private func newSheet() -> MoveSheet {
  MoveSheet(
    paneId: "p", source: "Laptop", harness: "Claude Code",
    computers: [(engineId: "e1", name: "Linux box"), (engineId: "e2", name: "Mac Studio")])
}

private func refused(_ reason: MoveRefusal) -> MoveOutcome {
  .refused(MoveRefused(side: .source, findings: [MoveFinding(reason: reason)]))
}

private func ready(_ sheet: inout MoveSheet, _ index: Int, _ found: MoveChecked) {
  sheet.apply(.checked(index: index, .checked(found)))
}

/// The page of a move that stopped: its lines and whether "Try again" is offered.
private func stoppedPage(_ sheet: MoveSheet) -> (lines: [String], tryAgain: Bool)? {
  guard case .ended(.stopped(let lines, let tryAgain)) = sheet.stage else {
    Issue.record("\(sheet.stage)")
    return nil
  }
  return (lines, tryAgain)
}

@Suite("The sheet of Move to…")
struct MoveSheetTests {
  @Test("the first computer that is ready is the choice, with its first project")
  func firstReady() throws {
    var sheet = newSheet()
    sheet.apply(.checked(index: 0, .stopped(refused(.repository_not_found))))
    #expect(sheet.chosen == nil)
    ready(&sheet, 1, checked())
    #expect(sheet.chosen == 1)
    #expect(sheet.project == 0)
    #expect(sheet.canMove)
    let made = try #require(sheet.choice)
    #expect(made.index == 1)
    #expect(made.choice.workspaceId == "one")
    #expect(made.choice.trustWorktree, "the sheet says the copy is trusted")
    #expect(!made.choice.cloneProject)
  }

  @Test("a project of another origin is moved only when the person says it is the same")
  func otherOrigin() {
    var sheet = newSheet()
    ready(&sheet, 0, checked())
    sheet.chooseProject(1)
    #expect(sheet.needsConfirmation)
    #expect(!sheet.canMove)
    let lines = sheet.projectLines(sheet.projects[1])
    #expect(lines.count == 2)
    #expect(lines[1].contains("https://fork.example/two"), "\(lines[1])")
    #expect(!lines[1].contains("https://host/a/b"), "\(lines[1])")
    sheet.confirmSameRepository = true
    #expect(sheet.canMove)
  }

  @Test("a running turn is stopped only when the person says so")
  func turnRunning() {
    var sheet = newSheet()
    ready(&sheet, 0, checked(turnRunning: true))
    #expect(sheet.turnRunning && sheet.continueWork)
    sheet.stopTurn = true
    #expect(sheet.choice?.choice.stopTurn == true)
  }

  @Test("a computer with no project of the repository that can clone it has Clone it there")
  func cloneIt() throws {
    var sheet = newSheet()
    ready(&sheet, 0, checked(projects: [], others: [], cloneable: true))
    #expect(sheet.canClone)
    #expect(sheet.cloneIt, "no project there, so cloning is the choice")
    let made = try #require(sheet.choice)
    #expect(made.choice.cloneProject)
    #expect(made.choice.workspaceId.isEmpty)
    #expect(made.choice.trustWorktree)
    #expect(sheet.trustNotice?.contains("Linux box") == true)
  }

  @Test("a computer that has a project is not offered a clone")
  func noCloneWithProject() {
    var sheet = newSheet()
    ready(&sheet, 0, checked(cloneable: true))
    #expect(!sheet.canClone)
    sheet.chooseClone()
    #expect(!sheet.cloneIt)
  }

  @Test("the sheet offers to push the branch after a refusal for size, once")
  func pushOffered() {
    var sheet = newSheet()
    sheet.apply(.checked(index: 0, .stopped(refused(.too_large))))
    #expect(sheet.canPush)
    let began = sheet.beginPush()
    #expect(began)
    guard case .pushing = sheet.stage else {
      Issue.record("\(sheet.stage)")
      return
    }
    sheet.apply(.pushed(.success(MovePushResult(branch: "main", head: "abc"))))
    // The first page again, every computer asked afresh, and no second push to offer.
    guard case .choosing = sheet.stage else {
      Issue.record("\(sheet.stage)")
      return
    }
    #expect(sheet.pushed)
    sheet.apply(.checked(index: 0, .stopped(refused(.too_large))))
    #expect(!sheet.canPush, "pushing again would not make the move smaller")
  }

  @Test("a push that did not work ends on its words and may be tried again")
  func pushFailed() {
    let failed = MoveOutcome.stopped(
      cause: .failed(ErrorKind.internal_error.rawValue), tryAgain: true)
    // The source refused, or failed with an error of its own: the words are the same.
    for outcome in [refused(.push_failed), failed] {
      var sheet = newSheet()
      sheet.apply(.checked(index: 0, .stopped(refused(.too_large))))
      _ = sheet.beginPush()
      sheet.apply(.pushed(.failure(MovePushFailure(outcome))))
      guard let page = stoppedPage(sheet) else { return }
      #expect(page.tryAgain && page.lines.count == 1)
      #expect(page.lines[0].contains("Check that Laptop can reach the origin"), "\(page.lines[0])")
      #expect(!sheet.pushed)
    }
  }

  @Test("a push that still runs is not a failure")
  func pushBusy() {
    var sheet = newSheet()
    sheet.apply(.checked(index: 0, .stopped(refused(.too_large))))
    _ = sheet.beginPush()
    let busy = MoveOutcome.stopped(cause: .failed(ErrorKind.pane_busy.rawValue), tryAgain: true)
    sheet.apply(.pushed(.failure(MovePushFailure(busy))))
    guard let page = stoppedPage(sheet) else { return }
    #expect(page.tryAgain && page.lines == [ClientPolicy.movePushBusy])
  }

  @Test("a refusal for size after pressing Move offers the push on its page")
  func pushOnThePage() {
    var sheet = newSheet()
    ready(&sheet, 0, checked())
    sheet.begin()
    sheet.apply(.ended(index: 0, refused(.too_large)))
    guard case .ended(.refused(_, _, let tooLarge)) = sheet.stage else {
      Issue.record("\(sheet.stage)")
      return
    }
    #expect(tooLarge)
    let began = sheet.beginPush()
    #expect(began)
  }

  @Test("a commit the carrier waits for is told, and a pause says the source still commits")
  func waitingForTheCommit() throws {
    var sheet = newSheet()
    ready(&sheet, 0, checked())
    sheet.begin()
    sheet.apply(.report(index: 0, .waiting(.source)))
    #expect(sheet.waiting == "Waiting for Laptop to finish the move." && sheet.silent == nil)
    sheet.apply(.report(index: 0, .waiting(.target)))
    #expect(sheet.waiting == "Waiting for Linux box to finish.")
    sheet.apply(.report(index: 0, .reached(.target)))
    #expect(sheet.waiting == nil)
    sheet.apply(.ended(index: 0, .paused(.committing)))
    let page = try #require(sheet.paused(MoveEnds(), now: Date()))
    #expect(
      page.lines.first?.hasPrefix("Laptop is still finishing the move to Linux box") == true)
    #expect(page.actions == [.cancelMove])
    sheet.apply(.ended(index: 0, .paused(.cancellingHere(committed: false))))
    let here = try #require(sheet.paused(MoveEnds(), now: Date()))
    #expect(here.lines.first?.hasPrefix("Laptop did not answer the cancel") == true)
    #expect(here.actions == [.cancelMove])
    sheet.apply(.ended(index: 0, .paused(.cancellingHere(committed: true))))
    let forced = try #require(sheet.paused(MoveEnds(), now: Date()))
    #expect(forced.lines.first?.hasPrefix("Laptop did not answer the cancel") == true)
    #expect(forced.actions == [.force])
  }

  @Test("the progress says the phase and the bytes, and which computer is silent")
  func progress() {
    var sheet = newSheet()
    ready(&sheet, 0, checked())
    sheet.begin()
    #expect(sheet.progress == nil)
    sheet.apply(.report(index: 0, .move("m1")))
    sheet.apply(.report(index: 0, .phase(.sending)))
    sheet.apply(.report(index: 0, .sent(done: 12_000_000, total: 40_000_000)))
    #expect(sheet.progress == MoveWords.sending(done: 12_000_000, total: 40_000_000))
    sheet.apply(.report(index: 0, .unreachable(.target)))
    #expect(sheet.silent == "Linux box is not answering. Soyeht keeps trying.")
    sheet.apply(.report(index: 0, .reached(.target)))
    #expect(sheet.silent == nil)
    #expect(sheet.moveId == "m1")
    sheet.apply(.report(index: 1, .phase(.packing)))
    #expect(sheet.progress == MoveWords.sending(done: 12_000_000, total: 40_000_000))
  }

  @Test("a move that stopped says what happened and that nothing was lost")
  func stopped() {
    var sheet = newSheet()
    ready(&sheet, 0, checked())
    sheet.begin()
    sheet.apply(.ended(index: 0, .stopped(cause: .cancelled, tryAgain: true)))
    guard let page = stoppedPage(sheet) else { return }
    #expect(
      page.lines == [ClientPolicy.moveCancelled, ClientPolicy.moveNothingLost] && page.tryAgain)
  }

  @Test("a release by force says the target may still run it")
  func forced() {
    var sheet = newSheet()
    ready(&sheet, 0, checked())
    sheet.begin()
    sheet.apply(.ended(index: 0, .stopped(cause: .forced, tryAgain: false)))
    guard let page = stoppedPage(sheet) else { return }
    #expect(page.lines.count == 1 && page.lines[0].contains("Linux box"))
  }

  @Test("a pause says what the person can do about it")
  func paused() throws {
    var sheet = newSheet()
    ready(&sheet, 0, checked())
    sheet.begin()
    sheet.apply(.report(index: 0, .move("m1")))
    sheet.apply(.ended(index: 0, .paused(.nowhere)))
    let page = try #require(sheet.paused(MoveEnds(), now: Date()))
    #expect(sheet.moveId == "m1" && !page.lines.isEmpty)
    #expect(page.actions.contains(.force) && page.actions.contains(.cancelMove))
    let decided = try #require(sheet.deciding(.force))
    #expect(decided.moveId == "m1" && decided.decision == .force && decided.index == 0)
  }

  @Test("Try again asks the computers afresh instead of returning with what they said")
  func tryAgain() {
    var sheet = newSheet()
    ready(&sheet, 0, checked())
    sheet.begin()
    sheet.apply(.ended(index: 0, .stopped(cause: .changedSinceCapture, tryAgain: true)))
    sheet.tryAgain()
    guard case .choosing = sheet.stage else {
      Issue.record("\(sheet.stage)")
      return
    }
    #expect(!sheet.canMove)
    guard case .checking = sheet.candidates[0].readiness else {
      Issue.record("\(sheet.candidates[0].readiness)")
      return
    }
  }

  @Test("Stop the turn and move runs what Move would run, with the switch on")
  func stopAndMove() throws {
    var sheet = newSheet()
    ready(&sheet, 0, checked(turnRunning: true))
    sheet.begin()
    sheet.apply(.ended(index: 0, refused(.turn_running)))
    let stopped = sheet.stopAndMove()
    let made = try #require(stopped)
    #expect(made.choice.stopTurn)
    #expect(made.index == 0)
  }

  @Test("a sheet over an open move is already on the computer that holds the other end")
  func overOpenMove() {
    let sheet = MoveSheet(
      paneId: "p", source: "Laptop", harness: "Claude Code",
      computers: [(engineId: "e1", name: "Linux box")], chosen: 0, moveId: "m1")
    guard case .moving = sheet.stage else {
      Issue.record("\(sheet.stage)")
      return
    }
    #expect(sheet.deciding(.finish)?.moveId == "m1")
    #expect(sheet.deciding(.finish)?.choice.paneId == "p")

    var saved = MoveChoice()
    saved.paneId = "p"
    saved.cloneProject = true
    saved.trustWorktree = true
    saved.stopTurn = true
    saved.continueWork = true
    let resumed = MoveSheet(
      paneId: "p", source: "Laptop", harness: "Claude Code",
      computers: [(engineId: "e1", name: "Linux box")], chosen: 0, moveId: "m1", choice: saved)
    #expect(resumed.deciding(.finish)?.choice == saved)
  }

  /// The `preselected` section of `contracts/vectors/move.json`, which the Windows and Linux app
  /// passes too.
  @Test("the sheet chooses the computer the vector says, step by step")
  func everyChoice() throws {
    for found in ContractVector.cases(try ContractVector.load("move")["preselected"], "cases") {
      let name = try need(found["name"].string, "name")
      try ContractVector.expectKeys(found, ["name", "computers", "steps"], name)
      let count = try need(found["computers"].int, name)
      var sheet = MoveSheet(
        paneId: "p", source: "Laptop", harness: "",
        computers: (0..<count).map { ("e\($0)", "Computer \($0)") })
      for step in try need(found["steps"].array, name) {
        try ContractVector.expectKeys(step, ["computer", "does", "chosen"], name)
        let does = try need(step["does"].string, name)
        if does == "asksAgain" {
          sheet.checkAgain()
          #expect(sheet.chosen == step["chosen"].int, "\(name): after \(does)")
          continue
        }
        let index = try need(step["computer"].int, name)
        switch does {
        case "ready": ready(&sheet, index, checked())
        case "refused":
          sheet.apply(.checked(index: index, .stopped(refused(.repository_not_found))))
        case "failed":
          let lost = MoveOutcome.stopped(cause: .cancelled, tryAgain: true)
          sheet.apply(.checked(index: index, .stopped(lost)))
        case "picked": sheet.choose(index)
        default: Issue.record("\(name): unknown step \(does)")
        }
        #expect(sheet.chosen == step["chosen"].int, "\(name): after \(does)")
      }
    }
  }

  @Test("a move that runs or waits for an answer is not closed with the sheet")
  func dismissing() {
    var sheet = newSheet()
    #expect(sheet.canDismiss)
    ready(&sheet, 0, checked())
    sheet.begin()
    #expect(!sheet.canDismiss)
    sheet.apply(.ended(index: 0, .paused(.nowhere)))
    #expect(sheet.canDismiss, "a pause cancels nothing: the pane shows the move again")
    sheet.apply(.ended(index: 0, .stopped(cause: .cancelled, tryAgain: true)))
    #expect(sheet.canDismiss)
  }

  @Test("computers that failed or refused are asked again, while ready ones keep their answer")
  func checkAgain() {
    var sheet = MoveSheet(
      paneId: "p", source: "Laptop", harness: "Claude Code",
      computers: [
        (engineId: "e1", name: "Linux box"), (engineId: "e2", name: "Mac Studio"),
        (engineId: "e3", name: "Mini"),
      ])
    sheet.apply(.checked(index: 0, .stopped(.stopped(cause: .failed("x"), tryAgain: true))))
    sheet.apply(.checked(index: 1, .stopped(refused(.harness_needs_login))))
    ready(&sheet, 2, checked())
    sheet.checkAgain()
    guard case .checking = sheet.candidates[0].readiness,
      case .checking = sheet.candidates[1].readiness,
      case .ready = sheet.candidates[2].readiness
    else {
      Issue.record("\(sheet.candidates.map(\.readiness))")
      return
    }
  }

  @Test("every request of the move family is known to the client as one")
  func family() {
    let named = Set(RequestMethod.allCases.filter { $0.rawValue.hasPrefix("move.") })
    #expect(RequestMethod.moveFamily == named)
  }

  @Test("an untrusted workspace stays listed with its words, is not preselected, and cannot move")
  func untrustedWorkspace() throws {
    let base = checked()
    let target = MoveTargetCheckResult(
      ready: true, refusals: [],
      workspaces: [
        workspace("untrusted", trust: .undecided),
        workspace("trusted", trust: .trusted),
      ],
      otherOrigins: [
        workspace("fork", origin: "https://fork.example/repo", trust: .restricted)
      ])
    var sheet = newSheet()
    ready(&sheet, 0, MoveChecked(summary: base.summary, warnings: [], target: target))

    #expect(sheet.projects.count == 3)
    #expect(sheet.project == 1)
    #expect(sheet.canMove)
    #expect(sheet.choice?.choice.workspaceId == "trusted")

    let untrustedNotice = MoveWords.fill(
      ClientPolicy.moveRefusalFolderNotTrusted, [("machine", "Linux box")])
    #expect(sheet.projectLines(sheet.projects[0]) == ["/work/untrusted", untrustedNotice])

    sheet.chooseProject(0)
    #expect(!sheet.canMove)
    #expect(sheet.choice == nil)
    #expect(sheet.trustNotice == nil)

    sheet.chooseProject(2)
    sheet.confirmSameRepository = true
    #expect(!sheet.canMove)
    #expect(sheet.choice == nil)
    #expect(sheet.projectLines(sheet.projects[2]).contains(untrustedNotice))

    let onlyUntrusted = MoveTargetCheckResult(
      ready: true, refusals: [],
      workspaces: [workspace("untrusted", trust: .undecided)], otherOrigins: [])
    var none = newSheet()
    ready(&none, 0, MoveChecked(summary: base.summary, warnings: [], target: onlyUntrusted))
    #expect(none.project == nil)
    #expect(!none.canMove)
  }
}
