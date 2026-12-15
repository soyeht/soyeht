import SoyehtProtocol

/// What a client says on screen about the safe defaults: the permission mode chip of an agent
/// pane's header, the trust chip of a workspace's folder, and the "Privacy" page of Preferences.
/// Every sentence is a `ClientPolicy` text, so the Mac and the desktop say the same, and the
/// rules here are the cases of `contracts/vectors/safe-defaults.json` (contract 25).
public enum SafeDefaultsPresentation {
  /// The permission mode chip: the harness's own name for the mode, and whether it approves
  /// every action without asking (drawn in the warning role).
  public struct PermissionChip: Equatable, Sendable {
    public let title: String
    public let fullAccess: Bool
    /// A change is being applied; the chip waits for the harness to confirm it.
    public let applying: Bool
    public let help: String
  }

  /// The trust chip of the workspace's folder. An undecided folder runs as a restricted one, so
  /// it reads "Restricted".
  public struct TrustChip: Equatable, Sendable {
    public let label: String
    public let restricted: Bool
    public let help: String
  }

  /// One line of the Privacy page; a heading introduces the lines after it.
  public struct PrivacyLine: Equatable, Sendable {
    public let text: String
    public let isHeading: Bool
  }

  /// `nil` when the agent announced no permission selector, so there is nothing to show.
  public static func permissionChip(_ modes: AgentPermissionModes) -> PermissionChip? {
    let shown = modes.pendingMode ?? modes.currentMode
    let title = shown?.name ?? modes.pending ?? modes.current
    guard let title else { return nil }
    let full = modes.currentMode?.fullAccess == true
    let help =
      full
      ? "\(ClientPolicy.permissionFullAccessNote) \(ClientPolicy.permissionChipHelp)"
      : ClientPolicy.permissionChipHelp
    return PermissionChip(
      title: title, fullAccess: full, applying: modes.pending != nil, help: help)
  }

  /// `nil` when the engine did not say (an engine that does not know the question).
  public static func trustChip(_ trust: ProjectTrust?) -> TrustChip? {
    switch trust {
    case nil:
      return nil
    case .trusted:
      return TrustChip(
        label: ClientPolicy.projectTrustStateTrusted, restricted: false,
        help: "\(ClientPolicy.projectTrustTrustedNote) \(ClientPolicy.projectTrustChipHelp)")
    case .undecided, .restricted:
      return TrustChip(
        label: ClientPolicy.projectTrustStateRestricted, restricted: true,
        help: "\(ClientPolicy.projectTrustRestrictedNote) \(ClientPolicy.projectTrustChipHelp)")
    }
  }

  /// The Privacy page, top to bottom. Each claim is checked against the code in
  /// `docs/contracts/25-safe-defaults.md`.
  public static let privacy: [PrivacyLine] = [
    line(ClientPolicy.privacyNoTelemetry),
    line(ClientPolicy.privacyLocal),
    line(ClientPolicy.privacyListening),
    heading(ClientPolicy.privacyNetworkHeading),
    line(ClientPolicy.privacyNetworkUpdates),
    line(ClientPolicy.privacyNetworkModels),
    line(ClientPolicy.privacyNetworkUsage),
    line(ClientPolicy.privacyNetworkAdapters),
    line(ClientPolicy.privacyNetworkSpeech),
    line(ClientPolicy.privacyNetworkAgents),
    line(ClientPolicy.privacyNetworkProviders),
    line(ClientPolicy.privacyNetworkWeb),
    line(ClientPolicy.privacyCrashes),
    line(ClientPolicy.privacyLicence),
    line(ClientPolicy.privacyPlatforms),
    line(ClientPolicy.privacyPolicyPointer),
  ]

  private static func line(_ text: String) -> PrivacyLine {
    PrivacyLine(text: text, isHeading: false)
  }

  private static func heading(_ text: String) -> PrivacyLine {
    PrivacyLine(text: text, isHeading: true)
  }
}
