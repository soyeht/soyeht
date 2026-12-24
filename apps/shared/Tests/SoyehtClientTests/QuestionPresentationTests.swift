import SoyehtProtocol
import Testing

@testable import SoyehtClient

private let questions: [QuestionPresentation] = [
  .loginStart, .appMove, .appMoveReplace,
  .appMoveReport(title: "Failed", report: "No.", offersRetry: true),
  .appMoveReport(title: "Moved", report: "Open it.", offersRetry: false),
  .closing(.runningPane),
  .removingMachine("studio", notes: []), .revokingDevice,
  .closing(CloseConfirmation(title: "Close a.rs?", message: "Stays.", isDestructive: false)),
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
    #expect(question.keys(of: .confirm) == [.returnKey])
    #expect(question.keys(of: .dismiss) == [.escape])
  } else {
    #expect(question.keys(of: .dismiss) == [.returnKey, .escape])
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
  #expect(question.title != QuestionPresentation.appMove.title, "so its sheet starts over")
}

@Test func theLoginStartAndMoveQuestionsAgreeOnReturn() {
  for question in [QuestionPresentation.loginStart, .appMove] {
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

@Test func replacingAndClosingKeepTheSafeAnswerOnReturn() {
  let replace = QuestionPresentation.appMoveReplace
  #expect(replace.answers == [.confirm, .dismiss])
  #expect(replace.label(of: .confirm) == ClientPolicy.appMoveReplace)
  #expect(replace.label(of: .dismiss) == ClientPolicy.cancel)

  let close = QuestionPresentation.closing(
    CloseConfirmation(title: "Close second?", message: "Gone.", confirmTitle: "Close workspace"))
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
  let question = QuestionPresentation.closing(asked)
  #expect(question.primary == .confirm)
  #expect(question.answers == [.dismiss, .confirm])
  #expect(CloseConfirmation.runningPane.isDestructive)
}

@Test func removingAMachineSaysWhatStaysThereAndReturnKeepsIt() {
  let notes = [ClientPolicy.machineRemoveMoveAway, ClientPolicy.machineRemoveWaitsADay]
  let question = QuestionPresentation.removingMachine("studio", notes: notes)
  #expect(question.title == "Remove studio?")
  let stays = "Its workspaces keep running on that machine. This window forgets it."
  #expect(question.message == ([stays] + notes).joined(separator: " "))
  #expect(QuestionPresentation.removingMachine("studio", notes: []).message == stays)
  #expect(question.label(of: .confirm) == "Remove")
  #expect(question.label(of: question.primary) == ClientPolicy.cancel)
}

@Test func revokingADeviceSaysWhatItLosesAndReturnKeepsIt() {
  let question = QuestionPresentation.revokingDevice
  #expect(question.title == "Revoke this device's access?")
  #expect(question.message == "Connections will close. Access will require pairing again.")
  #expect(question.label(of: .confirm) == "Revoke")
  #expect(question.label(of: question.primary) == ClientPolicy.cancel)
}
