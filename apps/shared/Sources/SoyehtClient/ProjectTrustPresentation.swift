import SoyehtProtocol

/// What the "Trust this folder?" sheet says in place of the question when the engine did not
/// record the answer (contract 18, section 3).
public struct ProjectTrustNotice: Equatable, Sendable {
  public let workspaceId: String
  /// One sentence: what did not happen and, for a refusal, what the folder is.
  public let message: String
  /// The engine's own words for why it refused; `nil` for any other failure.
  public let reason: String?
}

/// What the sheet shows while it is up.
public enum ProjectTrustSheetContent: Equatable, Sendable {
  case question(workspaceId: String)
  case notRecorded(ProjectTrustNotice)
}

/// The words and the default of the "Trust this folder?" sheet and what the editor's status line
/// says about a restricted folder. Every sentence is a `ClientPolicy` text, so the Mac, the
/// iPhone and the desktop say the same.
public enum ProjectTrustPresentation {
  public struct Choice: Equatable, Sendable {
    public let choice: ProjectTrustChoice
    public let label: String
    /// The choice Return picks: the safe one.
    public let isDefault: Bool
  }

  public static let title = ClientPolicy.projectTrustTitle
  public static let summary = ClientPolicy.projectTrustSummary
  public static let restrictedNote = ClientPolicy.projectTrustRestrictedNote

  /// The two answers, the safe default first.
  public static let choices: [Choice] = [
    Choice(choice: .restricted, label: ClientPolicy.projectTrustRestrict, isDefault: true),
    Choice(choice: .trusted, label: ClientPolicy.projectTrustTrust, isDefault: false),
  ]

  /// What the sheet says about an answer that failed with `error`, for a folder that is `trust`.
  /// A refusal for the role (`forbidden_role`) is the engine saying it cannot tell this app from
  /// another program, so nothing was recorded and the folder stays as it was; the engine's own
  /// words say why, so that an answer that is never kept is not a mystery. After any other
  /// failure the engine may have taken the answer, so nothing is claimed about the folder.
  static func notice(
    workspaceId: String, trust: ProjectTrust?, error: Error
  ) -> ProjectTrustNotice {
    guard case ClientFailure.remote(let kind, let words, _) = error,
      kind == ErrorKind.forbidden_role.rawValue
    else {
      return ProjectTrustNotice(
        workspaceId: workspaceId, message: ClientPolicy.projectTrustFailed, reason: nil)
    }
    return ProjectTrustNotice(
      workspaceId: workspaceId,
      message: trust == .trusted
        ? ClientPolicy.projectTrustRefusedTrusted : ClientPolicy.projectTrustRefusedRestricted,
      reason: words.isEmpty ? nil : words)
  }

  /// The help line of the editor's language marker. A restricted server, or one running with
  /// code execution off, says why instead of printing the state alone.
  public static func languageServerHelp(_ status: LspServerStatus?) -> String {
    guard let status else { return "No language server is active" }
    var line = "Language server: \(status.state.rawValue)"
    if let detail = status.detail { line += " · \(detail)" }
    if status.state == .restricted || status.safeMode == true {
      line += ". \(restrictedNote)"
    }
    return line
  }
}
