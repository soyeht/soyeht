import Observation
import SoyehtProtocol
import Testing
import os

@testable import SoyehtClient

private let questions: [QuestionPresentation] = [
  .loginStart, .appMove, .appMoveReplace,
  .appMoveReport(title: "Failed", report: "No.", offersRetry: true),
  .appMoveReport(title: "Moved", report: "Open it.", offersRetry: false),
  .closing(.runningPane(named: "zsh"), about: "p"),
  .closing(
    CloseConfirmation(title: "Close a.rs?", message: "Stays.", isDestructive: false), about: "p"),
  .startingOver(about: "p"),
  .removingHarness(name: "Mine", about: "mine"),
  .deletingSkill(name: "notes", about: "/skills/notes"),
  .deletingEntry(name: "a.rs", about: "/repo/a.rs"),
  .problem("The engine refused."),
  .recordingConsent(for: .agent, about: "p"),
  .capturedData(exportsPath: "/exports", about: "p"),
  .removingMachine("studio", notes: [], about: "m1"),
  .revokingDevice(name: "iPhone", about: "d1"),
  .removingTake(2, of: 3, lineId: "l1", variantId: "v2"),
  .discardingChanges(about: "beat-editor"),
  .quitLosingEdits(in: ["a.txt"]), .changingEngine("Connect", note: "Lost.", about: "m1"),
]

/// Raised by the app over whatever the person is typing, or asking consent.
private let withoutReturn: Set<String> = [
  "login-start", "app-move", "app-move-report:Failed", "app-move-report:Moved", "record-consent:p",
]

@Test(arguments: questions)
func aQuestionHasOneInkButtonAtTheTrailingEdgeAndNeverOneThatLosesSomething(
  question: QuestionPresentation
) {
  let kinds = question.answers.map(question.kind(of:))
  #expect(kinds.filter { $0 == .primary }.count == 1)
  #expect(question.answers.last == question.primary)
  #expect(question.answers.contains(.dismiss), "Escape always has an answer on screen")
  if question.isDestructive {
    #expect(question.primary == .dismiss, "Return never agrees to lose something")
    #expect(question.kind(of: .confirm) == .destructive)
    #expect(question.keys(of: .confirm) == [.commandDelete])
    #expect(question.keys(of: .dismiss) == [.returnKey, .escape])
  } else if question.confirmTitle != nil {
    let noReturn = withoutReturn.contains(question.id)
    #expect(question.keys(of: .confirm) == (noReturn ? [] : [.returnKey]))
    #expect(question.keys(of: .dismiss) == [.escape])
  } else {
    let byItself = withoutReturn.contains(question.id)
    #expect(question.keys(of: .dismiss) == (byItself ? [.escape] : [.returnKey, .escape]))
  }
}

@Test(arguments: questions)
func theKeyboardNeverStartsOnAnAnswerThatLosesSomething(question: QuestionPresentation) {
  let first = question.answers.first { question.takesKeyboard($0, started: false) }
  #expect(first != nil && first.map(question.kind(of:)) != .destructive)
  #expect(
    question.answers.allSatisfy { question.takesKeyboard($0, started: true) },
    "a Tab reaches every answer")
}

@Test func theReplaceQuestionStartsOnCancelThoughReplaceLeads() {
  let question = QuestionPresentation.appMoveReplace
  #expect(question.answers == [.confirm, .dismiss])
  #expect(question.kind(of: .confirm) == .destructive)
  #expect(question.answers.first { question.takesKeyboard($0, started: false) } == .dismiss)
  #expect(question.id != QuestionPresentation.appMove.id, "so it is a sheet of its own")
}

@Test func aReturnTypedAheadAnswersNeitherQuestionAskedAtLaunch() {
  for question in [QuestionPresentation.loginStart, .appMove] {
    #expect(question.answers.allSatisfy { !question.keys(of: $0).contains(.returnKey) })
    #expect(question.primary == .confirm)
    #expect(question.answers == [.dismiss, .confirm])
    #expect(question.kind(of: .dismiss) == .secondary)
    #expect(question.label(of: .dismiss) == ClientPolicy.loginStartNotNow)
  }
  #expect(QuestionPresentation.loginStart.title == ClientPolicy.loginStartQuestion)
  #expect(QuestionPresentation.loginStart.label(of: .confirm) == ClientPolicy.loginStartTurnOn)
  #expect(QuestionPresentation.appMove.message == ClientPolicy.appMoveSummary)
  #expect(QuestionPresentation.appMove.label(of: .confirm) == ClientPolicy.appMoveAction)
}

@Test func neitherAReportOfAMoveNorConsentIsAnsweredByReturn() {
  let asked: [QuestionPresentation] = [
    .appMoveReport(title: "T", report: "No.", offersRetry: true),
    .appMoveReport(title: "T", report: "Open it.", offersRetry: false),
    .recordingConsent(for: .agent, about: "p"),
  ]
  for question in asked {
    #expect(question.answers.allSatisfy { !question.keys(of: $0).contains(.returnKey) })
    #expect(question.keys(of: .dismiss) == [.escape])
  }
}

@Test func replacingAndClosingKeepTheSafeAnswerOnReturn() {
  let replace = QuestionPresentation.appMoveReplace
  #expect(replace.answers == [.confirm, .dismiss])
  #expect(replace.label(of: .confirm) == ClientPolicy.appMoveReplace)
  #expect(replace.label(of: .dismiss) == ClientPolicy.cancel)

  let close = QuestionPresentation.closing(
    CloseConfirmation(title: "Close second?", message: "Gone.", confirmTitle: "Close workspace"),
    about: "w")
  #expect(close.title == "Close second?" && close.message == "Gone.")
  #expect(close.answers == [.confirm, .dismiss])
  #expect(close.label(of: .confirm) == "Close workspace")
  #expect(close.label(of: .dismiss) == ClientPolicy.cancel)
}

@Test func aReportOffersARetryOnlyWhenThereCanBeOne() {
  let retry = QuestionPresentation.appMoveReport(title: "T", report: "No.", offersRetry: true)
  #expect(retry.message == "No. " + ClientPolicy.appMoveFailedLater)
  #expect(retry.answers == [.dismiss, .confirm])
  #expect(retry.label(of: .confirm) == ClientPolicy.tryAgain)

  let only = QuestionPresentation.appMoveReport(title: "T", report: "Open it.", offersRetry: false)
  #expect(only.message == "Open it.")
  #expect(only.answers == [.dismiss])
  #expect(only.kind(of: .dismiss) == .primary)
  #expect(only.label(of: .dismiss) == ClientPolicy.ok)
}

@Test func aCloseThatLosesNothingAgreesOnReturn() throws {
  let editor = PaneLayoutFixture.pane("p", workspace: "w", mode: .editor)
  let conflicted = FileDocument(
    fileId: "f", paneId: "p", workspaceId: "w", path: "/repo/a.rs", language: .plain_text,
    revision: "1", diskRevision: "2", lineCount: 1, byteCount: "1", dirty: true, conflicted: true,
    watching: true)
  let asked = try #require(PaneClosePolicy.confirmation(for: editor, file: conflicted))
  #expect(!asked.isDestructive, "the draft stays on the computer")
  let question = QuestionPresentation.closing(asked, about: "p")
  #expect(question.primary == .confirm)
  #expect(question.answers == [.dismiss, .confirm])
  #expect(CloseConfirmation.runningPane(named: "zsh").isDestructive)
}

@Test func aQuestionShownInPlaceOfAnotherTakesTheKeyboardOnItsOwnAnswer() {
  var keyboard = QuestionKeyboard()
  keyboard.gave(.appMove)

  let replace = QuestionPresentation.appMoveReplace
  #expect(replace.answers.first { keyboard.takes($0, of: replace) } == .dismiss)
  #expect(!keyboard.takes(.confirm, of: replace), "what the last one took counts for nothing")

  keyboard.gave(replace)
  #expect(replace.answers.allSatisfy { keyboard.takes($0, of: replace) }, "a Tab reaches both")
}

@Test func twoQuestionsWithOneTitleAreTwoQuestions() {
  let first = QuestionPresentation.closing(.runningPane(named: "zsh"), about: "first")
  let second = QuestionPresentation.closing(.runningPane(named: "zsh"), about: "second")
  #expect(first.title == second.title && first.id != second.id)

  var keyboard = QuestionKeyboard()
  keyboard.gave(first)
  #expect(!keyboard.takes(.confirm, of: second))
}

/// The words of a question can change while it stands: it stays the same sheet.
@Test func aQuestionKeepsItsIdentityWhenItsWordsChange() {
  func workspace(_ panes: String) -> QuestionPresentation {
    .closing(CloseConfirmation(title: "Close repo?", message: panes), about: "w")
  }
  #expect(workspace("its 2 panes").id == workspace("its pane").id)
}

@Test func whatIsDeletedOrEndedIsNeverOnReturn() {
  let plan = HarnessRace.KeepPlan(
    raceId: "r", workspaceId: "w", keptTaskId: "t",
    others: [HarnessRace.KeepPlan.Other(taskId: "u", paneId: "p")])
  let losing: [QuestionPresentation] = [
    .keepingRace(plan), .startingOver(about: "p"),
    .removingHarness(name: "Mine", about: "mine"), .deletingSkill(name: "notes", about: "/s"),
    .deletingEntry(name: "a.rs", about: "/a.rs"), .capturedData(exportsPath: "/e", about: "p"),
  ]
  for question in losing {
    #expect(question.primary == .dismiss, "\(question.id)")
    #expect(question.keys(of: .confirm) == [.commandDelete], "\(question.id)")
  }
}

@Test func whatCouldNotBeDoneIsOneButtonThatReturnAndEscapeGive() {
  let report = QuestionPresentation.problem("The engine refused.")
  #expect(report.title == "Could not complete" && report.message == "The engine refused.")
  #expect(report.answers == [.dismiss])
  #expect(report.label(of: .dismiss) == ClientPolicy.ok)
  #expect(report.keys(of: .dismiss) == [.returnKey, .escape])
  #expect(report.id == QuestionPresentation.problem("Another report.").id, "one sheet")
}

@Test func aSecondPressWhileAnAnswerIsAppliedGivesNothing() {
  var answering = QuestionAnswering()
  #expect(!answering.begin(asking: false) && !answering.isGiving)
  #expect(!answering.begin(repeatedKey: true) && !answering.isGiving)
  // `#expect` takes its value unchanged, so each press is made before it is judged.
  let first = answering.begin()
  let second = answering.begin()
  #expect(first && !second && answering.isGiving)
  answering.end()
  let next = answering.begin()
  #expect(next, "and the next question, or a retry, answers")
}

@MainActor @Test func aFailureRaisedAsASheetGoesIsShownAfterIt() {
  let turns = QuestionTurns()
  let failure = QuestionPresentation.problem("It could not be removed.")
  let asking = QuestionTurns.Sheet(in: turns)
  asking.appeared(showing: "remove-harness:mine")
  #expect(turns.turn(of: failure) == nil, "the first sheet is still there")
  #expect(turns.turn(of: nil) == nil)

  let comment = QuestionTurns.Sheet(in: turns)
  comment.appeared(showing: nil)
  asking.disappeared()
  #expect(turns.turn(of: failure) == nil, "a sheet that is no question holds it too")
  comment.disappeared()
  #expect(turns.turn(of: failure) == failure, "then it is shown")

  let own = QuestionTurns.Sheet(in: turns)
  own.appeared(showing: failure.id)
  QuestionTurns.Sheet(in: turns).appeared(showing: nil)
  #expect(turns.turn(of: failure) == failure, "once up, nothing sends it away")
}

@MainActor @Test func aSheetTornDownWithoutSayingSoWakesWhoWaits() async {
  let turns = QuestionTurns()
  let failure = QuestionPresentation.problem("It could not be removed.")
  var asking: QuestionTurns.Sheet? = QuestionTurns.Sheet(in: turns)
  asking?.appeared(showing: nil)
  let woken = OSAllocatedUnfairLock(initialState: false)
  withObservationTracking {
    #expect(turns.turn(of: failure) == nil)
  } onChange: {
    woken.withLock { $0 = true }
  }
  asking = nil
  // The suite's wait grows with the load: a fixed limit counts the queue of the main actor.
  let released = await settle { woken.withLock { $0 } }
  #expect(released, "releasing the sheet wakes who waits")
  #expect(turns.turn(of: failure) == failure)
}

@Test func removingAMachineSaysWhatStaysThereAndReturnKeepsIt() {
  let notes = [ClientPolicy.machineRemoveMoveAway, ClientPolicy.machineRemoveWaitsADay]
  let question = QuestionPresentation.removingMachine("studio", notes: notes, about: "m1")
  #expect(question.title == "Remove studio?")
  let stays = "Its workspaces keep running on that machine. This window forgets it."
  #expect(question.message == ([stays] + notes).joined(separator: " "))
  #expect(QuestionPresentation.removingMachine("studio", notes: [], about: "m1").message == stays)
  #expect(question.label(of: .confirm) == "Remove")
  #expect(question.label(of: question.primary) == ClientPolicy.cancel)
  let namesake = QuestionPresentation.removingMachine("studio", notes: notes, about: "m2")
  #expect(namesake.title == question.title && namesake.id != question.id, "two machines")
}

@Test func revokingADeviceSaysWhatItLosesAndReturnKeepsIt() {
  let question = QuestionPresentation.revokingDevice(name: "iPhone", about: "d1")
  #expect(question.title == "Revoke access of \u{201C}iPhone\u{201D}?")
  #expect(question.message == "Connections will close. Access will require pairing again.")
  #expect(question.label(of: .confirm) == "Revoke")
  #expect(question.label(of: question.primary) == ClientPolicy.cancel)
  let other = QuestionPresentation.revokingDevice(name: "iPhone", about: "d2")
  #expect(other.id != question.id)
  #expect(
    QuestionPresentation.revokingDevice(name: " ", about: "d3").title
      == "Revoke this device's access?")
}

@Test func deletingAnIdeaRemovingATakeAndDiscardingChangesKeepOnReturn() throws {
  let blank = BeatCard(
    beatId: "b0", title: " ", body: "\n", category: .story, order: 0, sceneId: nil)
  #expect(QuestionPresentation.deletingIdea(blank) == nil)
  let titled = BeatCard(
    beatId: "b1", title: "Opening", body: "", category: .story, order: 0, sceneId: nil)
  let idea = try #require(QuestionPresentation.deletingIdea(titled))
  #expect(idea.title == "Delete \u{201C}Opening\u{201D}?")
  #expect(idea.primary == .dismiss && idea.keys(of: .confirm) == [.commandDelete])
  let noteOnly = BeatCard(
    beatId: "b2", title: "", body: "A note", category: .story, order: 1, sceneId: nil)
  let sceneOnly = BeatCard(
    beatId: "b3", title: "", body: "", category: .story, order: 2, sceneId: "s1")
  #expect(QuestionPresentation.deletingIdea(noteOnly)?.title == "Delete this idea?")
  #expect(QuestionPresentation.deletingIdea(sceneOnly)?.id != idea.id)

  let take = QuestionPresentation.removingTake(2, of: 3, lineId: "l1", variantId: "v2")
  let otherTake = QuestionPresentation.removingTake(2, of: 3, lineId: "l1", variantId: "v3")
  #expect(take.title == "Remove take 2 of 3?" && take.id != otherTake.id)
  #expect(take.primary == .dismiss && take.keys(of: .confirm) == [.commandDelete])

  let discard = QuestionPresentation.discardingChanges(about: "beat-editor")
  #expect(discard.title == "Discard your changes?" && discard.primary == .dismiss)
  #expect(discard.keys(of: .dismiss) == [.returnKey, .escape])
}
