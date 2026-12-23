import SoyehtProtocol
import Testing

@testable import SoyehtClient

private let questions: [QuestionPresentation] = [
  .loginStart, .appMove, .appMoveReplace,
  .appMoveReport(title: "Failed", report: "No.", offersRetry: true),
  .appMoveReport(title: "Moved", report: "Open it.", offersRetry: false),
  .closing(.runningPane),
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
  #expect(question.initialFocus == question.primary, "Space and Return do the same")
  #expect(question.kind(of: question.initialFocus) != .destructive)
  if question.isDestructive {
    #expect(question.primary == .dismiss, "Return never agrees to lose something")
    #expect(question.initialFocus == .dismiss, "nor does Space")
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
