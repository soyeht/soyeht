import SoyehtProtocol

/// A question the app asks in its own flat sheet (ADR 0191), never in a system alert: the words
/// and at most two answers. The rules of the keyboard and of the buttons are here: Return gives
/// `primary`, the one ink button, Escape gives `.dismiss`, an answer that loses something is
/// never `primary`, and it has Command-Delete, the platform's key for throwing something away.
/// A question that appears by itself takes no Return: one typed ahead must agree to nothing.
/// With macOS keyboard navigation on, the keyboard never starts on it either, so Space cannot
/// give it: it takes a Tab.
public struct QuestionPresentation: Equatable, Identifiable, Sendable {
  public enum Answer: Equatable, Sendable {
    /// Does what the question proposes.
    case confirm
    /// Changes nothing: Cancel, Not now, OK.
    case dismiss
  }

  public enum ButtonKind: Equatable, Sendable {
    case primary, secondary, destructive
  }

  public enum Key: Equatable, Sendable {
    case returnKey, escape, commandDelete
  }

  /// What is asked, and about what: not the words, which can change while the question stands.
  /// Another identity is another sheet, with a keyboard of its own.
  public let id: String
  public let title: String
  public let message: String
  /// Nil for a message that proposes nothing.
  public let confirmTitle: String?
  public let dismissTitle: String
  public let isDestructive: Bool

  public init(
    id: String, title: String, message: String, confirmTitle: String? = nil,
    dismissTitle: String, isDestructive: Bool = false
  ) {
    self.id = id
    self.title = title
    self.message = message
    self.confirmTitle = confirmTitle
    self.dismissTitle = dismissTitle
    self.isDestructive = isDestructive
  }

  public var primary: Answer { confirmTitle != nil && !isDestructive ? .confirm : .dismiss }

  /// The answers in the order they are drawn, the primary at the trailing edge.
  public var answers: [Answer] {
    guard confirmTitle != nil else { return [.dismiss] }
    return primary == .confirm ? [.dismiss, .confirm] : [.confirm, .dismiss]
  }

  public func label(of answer: Answer) -> String {
    if answer == .confirm, let confirmTitle { return confirmTitle }
    return dismissTitle
  }

  public func kind(of answer: Answer) -> ButtonKind {
    if answer == primary { return .primary }
    return answer == .confirm && isDestructive ? .destructive : .secondary
  }

  /// Whether `answer` may hold the keyboard. macOS, with keyboard navigation on, starts it on
  /// the first button that may, so one that loses something may only once another has held it
  /// (`started`).
  public func takesKeyboard(_ answer: Answer, started: Bool) -> Bool {
    started || kind(of: answer) != .destructive
  }

  private static let moveReportID = "app-move-report:"
  private static let consentID = "record-consent:"

  /// What the app raises by itself, over whatever the person is typing: the two questions at
  /// launch and the report of a move.
  private var appearsByItself: Bool {
    self == .loginStart || self == .appMove || id.hasPrefix(Self.moveReportID)
  }

  /// Consent is given by choosing it.
  private var asksConsent: Bool { id.hasPrefix(Self.consentID) }

  /// The keys that give `answer`.
  public func keys(of answer: Answer) -> [Key] {
    var keys: [Key] = []
    if answer == primary, !appearsByItself, !asksConsent { keys.append(.returnKey) }
    if answer == .dismiss { keys.append(.escape) }
    if kind(of: answer) == .destructive { keys.append(.commandDelete) }
    return keys
  }

  /// What a person is asked before a pane or a workspace goes (`PaneClosePolicy`). `subject` is
  /// the identifier of what closes.
  public static func closing(_ confirmation: CloseConfirmation, about subject: String) -> Self {
    Self(id: "close:" + subject, confirmation: confirmation)
  }

  /// Before an avatar pane's conversation starts over (`PaneResetPolicy`).
  public static func startingOver(about paneId: String) -> Self {
    Self(id: "start-over:" + paneId, confirmation: PaneResetPolicy.confirmation)
  }

  /// Before one pane of a harness race is kept and the other tasks of the race are cancelled.
  public static func keepingRace(_ plan: HarnessRace.KeepPlan) -> Self {
    losing(
      id: "keep-race:" + plan.keptTaskId, title: plan.confirmTitle, message: plan.confirmDetail,
      confirmTitle: "Keep this one")
  }

  public static func removingHarness(name: String, about harnessId: String) -> Self {
    losing(
      id: "remove-harness:" + harnessId, title: "Remove \(name)?",
      message: "Open panes using this agent must be closed first.", confirmTitle: "Remove")
  }

  public static func deletingSkill(name: String, about path: String) -> Self {
    losing(
      id: "delete-skill:" + path, title: "Delete the skill \u{201C}\(name)\u{201D}?",
      message: "Its folder and every file in it are deleted.", confirmTitle: "Delete")
  }

  /// Before a file or folder goes from a host that has no trash for it.
  public static func deletingEntry(name: String, about path: String) -> Self {
    losing(
      id: "delete-entry:" + path, title: "Delete \(name) permanently?",
      message: "The engine host has no trash for this item, so it cannot be put back.",
      confirmTitle: "Delete")
  }

  /// Before an experiment starts to record what a pane shows.
  public static func recordingConsent(for mode: PaneMode, about paneId: String) -> Self {
    Self(
      id: consentID + paneId,
      title: ExperimentCapturePresentation.consentTitle(for: mode),
      message: ExperimentCapturePresentation.consentMessage(for: mode),
      confirmTitle: "Start recording", dismissTitle: ClientPolicy.cancel)
  }

  /// After a recording stopped: the data stays unless the person deletes it.
  public static func capturedData(exportsPath: String, about paneId: String) -> Self {
    Self(
      id: "captured-data:" + paneId, title: "Keep the captured experiment data?",
      message: "Recording has stopped. Delete removes only this pane's recorded segments."
        + " Export files remain at \(exportsPath).",
      confirmTitle: "Delete captured data", dismissTitle: "Keep data", isDestructive: true)
  }

  /// What the app could not do: a message, which proposes nothing.
  public static func problem(_ report: String) -> Self {
    Self(id: "problem", title: "Could not complete", message: report, dismissTitle: ClientPolicy.ok)
  }

  /// Before a saved machine is forgotten: `notes` say what stays behind there.
  public static func removingMachine(_ name: String, notes: [String], about id: String) -> Self {
    Self(
      id: "remove-machine:" + id, title: "Remove \(name)?",
      message: (["Its workspaces keep running on that machine. This window forgets it."] + notes)
        .joined(separator: " "),
      confirmTitle: "Remove", dismissTitle: ClientPolicy.cancel, isDestructive: true)
  }

  /// Before an idea card is deleted from the idea board, or `nil` when it has no title, note or
  /// scene and can be deleted at once.
  public static func deletingIdea(_ beat: BeatCard) -> Self? {
    let title = beat.title.trimmingCharacters(in: .whitespacesAndNewlines)
    let note = beat.body.trimmingCharacters(in: .whitespacesAndNewlines)
    let hasScene =
      beat.sceneId?.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty == false
    guard !title.isEmpty || !note.isEmpty || hasScene else { return nil }
    let heading = title.isEmpty ? "Delete this idea?" : "Delete \u{201C}\(title)\u{201D}?"
    return losing(
      id: "delete-idea:" + beat.beatId, title: heading,
      message: "This idea will be removed from the idea board and cannot be undone.",
      confirmTitle: "Delete")
  }

  /// Before an alternate take of a screenplay line is removed. `take` is 1-based.
  public static func removingTake(
    _ take: Int, of total: Int, lineId: String, variantId: String
  ) -> Self {
    losing(
      id: "remove-take:\(lineId):\(variantId)",
      title: "Remove take \(take) of \(total)?",
      message: "This alternate take will be removed and cannot be undone.",
      confirmTitle: "Remove")
  }

  /// Before a form sheet throws away fields that differ from what it opened with.
  public static func discardingChanges(about sheet: String) -> Self {
    losing(
      id: "discard-changes:" + sheet, title: "Discard your changes?",
      message: "Your edits in this form will be lost.",
      confirmTitle: "Discard")
  }

  /// Before a paired device loses its access to this computer.
  public static func revokingDevice(name: String, about deviceId: String) -> Self {
    let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
    let title =
      trimmed.isEmpty
      ? PairingCopy.revokeQuestion
      : "Revoke access of \u{201C}\(trimmed)\u{201D}?"
    return losing(
      id: "revoke-device:" + deviceId, title: title, message: PairingCopy.revokeNote,
      confirmTitle: PairingCopy.revoke)
  }

  /// The one question before the engine is set up to start at login.
  public static let loginStart = Self(
    id: "login-start", title: ClientPolicy.loginStartQuestion,
    message: ClientPolicy.loginStartSummary + " " + ClientPolicy.loginStartLater,
    confirmTitle: ClientPolicy.loginStartTurnOn, dismissTitle: ClientPolicy.loginStartNotNow)

  /// The one offer to move a released app into Applications (ADR 0120).
  public static let appMove = Self(
    id: "app-move", title: ClientPolicy.appMoveQuestion, message: ClientPolicy.appMoveSummary,
    confirmTitle: ClientPolicy.appMoveAction, dismissTitle: ClientPolicy.loginStartNotNow)

  /// Before the copy that is already in Applications goes to the Trash.
  public static let appMoveReplace = Self(
    id: "app-move-replace", title: ClientPolicy.appMoveReplaceQuestion,
    message: ClientPolicy.appMoveReplaceSummary, confirmTitle: ClientPolicy.appMoveReplace,
    dismissTitle: ClientPolicy.cancel, isDestructive: true)

  /// A move that did not end in a new copy opening.
  public static func appMoveReport(title: String, report: String, offersRetry: Bool) -> Self {
    Self(
      id: moveReportID + title, title: title,
      message: offersRetry ? report + " " + ClientPolicy.appMoveFailedLater : report,
      confirmTitle: offersRetry ? ClientPolicy.tryAgain : nil, dismissTitle: ClientPolicy.ok)
  }

  private init(id: String, confirmation: CloseConfirmation) {
    self.init(
      id: id, title: confirmation.title, message: confirmation.message,
      confirmTitle: confirmation.confirmTitle, dismissTitle: ClientPolicy.cancel,
      isDestructive: confirmation.isDestructive)
  }

  /// A question whose agreement loses something, with Cancel beside it.
  private static func losing(
    id: String, title: String, message: String, confirmTitle: String
  ) -> Self {
    Self(
      id: id, title: title, message: message, confirmTitle: confirmTitle,
      dismissTitle: ClientPolicy.cancel, isDestructive: true)
  }
}

/// One answer at a time. A second press while one is being applied gives nothing, whether or not
/// the buttons have been drawn as disabled again: not every answer is safe to give twice.
public struct QuestionAnswering: Equatable, Sendable {
  public private(set) var isGiving = false

  public init() {}

  /// Whether this press answers. Until `end`, no other does; a question that is already going away
  /// (`!asking`) or a held key (`repeatedKey`) gives nothing.
  public mutating func begin(asking: Bool = true, repeatedKey: Bool = false) -> Bool {
    if !asking || repeatedKey || isGiving { return false }
    isGiving = true
    return true
  }

  public mutating func end() { isGiving = false }
}

/// Whether macOS, with keyboard navigation on, has given the keyboard to a button of the
/// question on screen. Another question, also one shown in place of the first, starts over.
public struct QuestionKeyboard: Equatable, Sendable {
  private var startedFor: QuestionPresentation.ID?

  public init() {}

  /// A button of `question` has the keyboard.
  public mutating func gave(_ question: QuestionPresentation) { startedFor = question.id }

  public func takes(
    _ answer: QuestionPresentation.Answer, of question: QuestionPresentation
  ) -> Bool {
    question.takesKeyboard(answer, started: startedFor == question.id)
  }
}
