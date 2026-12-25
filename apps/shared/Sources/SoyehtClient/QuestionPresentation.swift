import SoyehtProtocol

/// A question the app asks in its own flat sheet (ADR 0191), never in a system alert: the words
/// and at most two answers. The rules of the keyboard and of the buttons are here: Return gives
/// `primary`, the one ink button, Escape gives `.dismiss`, an answer that loses something is
/// never `primary`, and it has Command-Delete, the platform's key for throwing something away.
/// With macOS keyboard navigation on, the keyboard never starts on it either, so Space cannot
/// give it: it takes a Tab.
public struct QuestionPresentation: Equatable, Sendable {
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

  public let title: String
  public let message: String
  /// Nil for a message that proposes nothing.
  public let confirmTitle: String?
  public let dismissTitle: String
  public let isDestructive: Bool

  public init(
    title: String, message: String, confirmTitle: String? = nil, dismissTitle: String,
    isDestructive: Bool = false
  ) {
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

  /// The keys that give `answer`.
  public func keys(of answer: Answer) -> [Key] {
    var keys: [Key] = []
    if answer == primary { keys.append(.returnKey) }
    if answer == .dismiss { keys.append(.escape) }
    if kind(of: answer) == .destructive { keys.append(.commandDelete) }
    return keys
  }

  /// What a person is asked before a pane or a workspace goes (`PaneClosePolicy`).
  public static func closing(_ confirmation: CloseConfirmation) -> Self {
    Self(
      title: confirmation.title, message: confirmation.message,
      confirmTitle: confirmation.confirmTitle, dismissTitle: ClientPolicy.cancel,
      isDestructive: confirmation.isDestructive)
  }

  /// Before a saved machine is forgotten: `notes` say what stays behind there.
  public static func removingMachine(_ name: String, notes: [String]) -> Self {
    Self(
      title: "Remove \(name)?",
      message: (["Its workspaces keep running on that machine. This window forgets it."] + notes)
        .joined(separator: " "),
      confirmTitle: "Remove", dismissTitle: ClientPolicy.cancel, isDestructive: true)
  }

  /// Before a paired device loses its access to this computer.
  public static let revokingDevice = Self(
    title: PairingCopy.revokeQuestion,
    message: "Connections will close. Access will require pairing again.",
    confirmTitle: "Revoke", dismissTitle: ClientPolicy.cancel, isDestructive: true)

  /// The one question before the engine is set up to start at login.
  public static let loginStart = Self(
    title: ClientPolicy.loginStartQuestion,
    message: ClientPolicy.loginStartSummary + " " + ClientPolicy.loginStartLater,
    confirmTitle: ClientPolicy.loginStartTurnOn, dismissTitle: ClientPolicy.loginStartNotNow)

  /// The one offer to move a released app into Applications (ADR 0120).
  public static let appMove = Self(
    title: ClientPolicy.appMoveQuestion, message: ClientPolicy.appMoveSummary,
    confirmTitle: ClientPolicy.appMoveAction, dismissTitle: ClientPolicy.loginStartNotNow)

  /// Before the copy that is already in Applications goes to the Trash.
  public static let appMoveReplace = Self(
    title: ClientPolicy.appMoveReplaceQuestion, message: ClientPolicy.appMoveReplaceSummary,
    confirmTitle: ClientPolicy.appMoveReplace, dismissTitle: ClientPolicy.cancel,
    isDestructive: true)

  /// A move that did not end in a new copy opening.
  public static func appMoveReport(title: String, report: String, offersRetry: Bool) -> Self {
    Self(
      title: title,
      message: offersRetry ? report + " " + ClientPolicy.appMoveFailedLater : report,
      confirmTitle: offersRetry ? ClientPolicy.tryAgain : nil, dismissTitle: ClientPolicy.ok)
  }
}
