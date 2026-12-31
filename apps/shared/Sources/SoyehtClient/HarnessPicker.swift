import Foundation
import SoyehtProtocol

public enum HarnessPickerGroup: Int, CaseIterable, Sendable {
  case ready
  case notChecked
  case signIn
  case checkSetup
  case unavailable

  public var title: String {
    switch self {
    case .ready: "Ready"
    case .notChecked: "Not checked"
    case .signIn: "Sign in"
    case .checkSetup: "Check setup"
    case .unavailable: "Not installed"
    }
  }
}

public struct HarnessPickerSection: Sendable {
  public let group: HarnessPickerGroup
  public let items: [HarnessInfo]

  public init(group: HarnessPickerGroup, items: [HarnessInfo]) {
    self.group = group
    self.items = items
  }
}

/// A picker's harnesses split for display: the installed ones in readiness groups,
/// then everything else under one collapsed "More agents" entry, so a catalogue
/// of dozens of registry adapters does not bury the few that can run.
public struct HarnessPickerLayout: Sendable {
  public static let moreTitle = "More agents"

  public let sections: [HarnessPickerSection]
  /// Harnesses that are not installed, in readiness-group order, then by name.
  public let more: [HarnessInfo]

  public init(sections: [HarnessPickerSection], more: [HarnessInfo]) {
    self.sections = sections
    self.more = more
  }

  public var isEmpty: Bool { sections.isEmpty && more.isEmpty }
}

public enum HarnessPickerContentState: Sendable, Equatable {
  case loading
  case failed
  case emptyCatalogue
  case noMatches
  case results
}

public enum ModelPickerContentState: Sendable, Equatable {
  case loading
  case failed
  case unavailable
  case empty
  case results
}

public enum HarnessPickerModel {
  public static func contentState(
    harnesses: [HarnessInfo], query: String, loading: Bool, failed: Bool = false
  ) -> HarnessPickerContentState {
    if loading && harnesses.isEmpty { return .loading }
    if failed && harnesses.isEmpty { return .failed }
    if harnesses.isEmpty { return .emptyCatalogue }
    return layout(harnesses, query: query).isEmpty ? .noMatches : .results
  }

  public static func modelContentState(
    catalogue: AgentCatalogue?, loading: Bool, failed: Bool = false
  ) -> ModelPickerContentState {
    if loading && catalogue == nil { return .loading }
    if failed && catalogue == nil { return .failed }
    guard let catalogue else { return .unavailable }
    return catalogue.models.isEmpty ? .empty : .results
  }

  public static func modelLabel(for model: ModelInfo) -> String {
    model.observedRefusal == nil ? model.name : "\(model.name) — refused"
  }

  public static func modelRefusalReason(for model: ModelInfo?) -> String? {
    model?.observedRefusal?.reason
  }

  public static func sections(
    _ harnesses: [HarnessInfo], query: String = ""
  ) -> [HarnessPickerSection] {
    let filtered = harnesses.filter { matches($0, query: query) }
    return HarnessPickerGroup.allCases.compactMap { group in
      let items = filtered.filter { pickerGroup(for: $0) == group }.sorted(by: ordered)
      return items.isEmpty ? nil : HarnessPickerSection(group: group, items: items)
    }
  }

  /// The picker's display layout. Every harness appears exactly once; the order is
  /// a pure function of the catalogue, so it never shifts between refreshes.
  public static func layout(_ harnesses: [HarnessInfo], query: String = "") -> HarnessPickerLayout {
    let grouped = sections(harnesses, query: query)
    return HarnessPickerLayout(
      sections: grouped.compactMap { section in
        let items = section.items.filter(isInstalled)
        return items.isEmpty ? nil : HarnessPickerSection(group: section.group, items: items)
      },
      more: grouped.flatMap { $0.items.filter { !isInstalled($0) } })
  }

  /// Whether the harness is present on this machine: it has opened a session, or
  /// its executable resolves and the engine did not report it as reachable only
  /// through an unverified package runner.
  public static func isInstalled(_ harness: HarnessInfo) -> Bool {
    setupState(for: harness) == .ready || (harness.available && harness.installed != false)
  }

  public static func matches(_ harness: HarnessInfo, query: String) -> Bool {
    let needle = query.trimmingCharacters(in: .whitespacesAndNewlines)
    return needle.isEmpty || harness.name.localizedCaseInsensitiveContains(needle)
      || harness.id.localizedCaseInsensitiveContains(needle)
  }

  public static func defaultHarness(
    in harnesses: [HarnessInfo], excluding excludedId: String? = nil,
    preferredId: String? = nil
  ) -> HarnessInfo? {
    let candidates = harnesses.filter { $0.available && $0.id != excludedId }
    if let preferredId, let preferred = candidates.first(where: { $0.id == preferredId }) {
      return preferred
    }
    // A fresh machine with one harness found: the person has nothing to choose from.
    let found = candidates.filter { shownState(for: $0) == .ready }
    if found.count == 1, let only = found.first { return only }
    return candidates.filter { setupState(for: $0) == .ready }.sorted {
      let left = Int64($0.lastReadyAtMs ?? "") ?? 0
      let right = Int64($1.lastReadyAtMs ?? "") ?? 0
      return left == right ? ordered($0, $1) : left > right
    }.first
  }

  /// Keeps `selectedId` while it is still an available choice; otherwise picks the default.
  public static func resolvedSelection(
    _ selectedId: String, in available: [HarnessInfo], preferredId: String? = nil
  ) -> String {
    if available.contains(where: { $0.id == selectedId }) { return selectedId }
    return defaultHarness(in: available, preferredId: preferredId)?.id ?? ""
  }

  public static func setupState(for harness: HarnessInfo) -> HarnessSetupState {
    if let state = harness.setupState { return state }
    if !harness.available { return .not_installed }
    if harness.capabilities.contains(where: { $0.result == .unauthenticated }) {
      return .sign_in
    }
    return .not_checked
  }

  /// The state a picker shows for a harness. A harness the engine found on this machine and has
  /// not started yet groups with the usable ones, as the setup checklist shows it (`found`), and
  /// reads "Installed" (`statusLabel`), not "Ready": "not checked" is the engine's word for a
  /// session nobody has opened, and a person reads it as a missing check. The default choice
  /// prefers a session that opened (`setupState(for:)`), and takes the one harness found when
  /// there is only one.
  public static func shownState(for harness: HarnessInfo) -> HarnessSetupState {
    let state = setupState(for: harness)
    return state == .not_checked && harness.available && harness.installed != false
      ? .ready : state
  }

  /// Whether "More agents" is kept open without asking: while searching, when nothing installed
  /// is left to show, or when the chosen harness lives there.
  public static func moreForcedExpanded(
    query: String, layout: HarnessPickerLayout, selectedId: String
  ) -> Bool {
    !query.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
      || layout.sections.isEmpty || layout.more.contains { $0.id == selectedId }
  }

  /// Whether a picker shows the "More agents" entries: on request, or when kept open.
  public static func moreExpanded(
    requested: Bool, query: String, layout: HarnessPickerLayout, selectedId: String
  ) -> Bool {
    requested || moreForcedExpanded(query: query, layout: layout, selectedId: selectedId)
  }

  /// The symbol a picker row shows for a setup state.
  public static func statusSymbol(_ state: HarnessSetupState) -> String {
    switch state {
    case .ready: "checkmark.circle.fill"
    case .not_checked: "circle.dotted"
    case .sign_in: "person.crop.circle.badge.exclamationmark"
    case .check_setup, .unknown: "wrench.and.screwdriver"
    case .not_installed: "minus.circle"
    }
  }

  public static func pickerGroup(for harness: HarnessInfo) -> HarnessPickerGroup {
    switch shownState(for: harness) {
    case .ready: return .ready
    case .not_checked: return .notChecked
    case .sign_in: return .signIn
    case .check_setup, .unknown: return .checkSetup
    case .not_installed: return .unavailable
    }
  }

  /// What a picker watches to choose again when a harness is found, lost or changes status.
  public static func availabilityKeys(_ harnesses: [HarnessInfo]) -> [String] {
    harnesses.map { "\($0.id):\($0.available):\(statusLabel(for: $0))" }
  }

  /// What the engine's trouble with the machine's environment says.
  public static func environmentIssueText(_ issue: HarnessEnvironmentIssue) -> String {
    switch issue {
    case .missing_shell: ClientPolicy.harnessEnvironmentMissingShell
    case .unsupported_shell: ClientPolicy.harnessEnvironmentUnsupportedShell
    case .unavailable_shell: ClientPolicy.harnessEnvironmentUnavailableShell
    case .probe_failed: ClientPolicy.harnessEnvironmentProbeFailed
    case .probe_timed_out: ClientPolicy.harnessEnvironmentProbeTimedOut
    case .output_too_large: ClientPolicy.harnessEnvironmentOutputTooLarge
    case .invalid_output: ClientPolicy.harnessEnvironmentInvalidOutput
    case .unknown: ClientPolicy.harnessEnvironmentUnknown
    }
  }

  public static func statusLabel(for harness: HarnessInfo) -> String {
    if let runner = missingRunner(for: harness) { return "Needs \(runner)" }
    // Found and never started is not "Ready": no session has opened yet.
    if setupState(for: harness) == .not_checked && shownState(for: harness) == .ready {
      return "Installed"
    }
    return switch shownState(for: harness) {
    case .ready: "Ready"
    case .not_checked: "Not checked"
    case .sign_in: "Sign in"
    case .check_setup, .unknown: "Check setup"
    case .not_installed: "Not installed"
    }
  }

  /// What starting an adapter that a package runner fetches does, before the person starts it
  /// (ADR 0143): the package it downloads and runs, and whether the engine installs it from a
  /// lockfile it carries or the runner fetches it and its dependencies unchecked.
  static func downloadNotice(for harness: HarnessInfo) -> String {
    guard let package = harness.package else {
      return "Starting it downloads and runs this agent's adapter package, "
        + "which Soyeht has not checked."
    }
    if harness.packageLocked == true {
      return "Starting it installs \(package) once from a lockfile Soyeht carries, "
        + "with every package checked, then runs it from there."
    }
    return "Starting it downloads and runs \(package) and its dependencies from the package "
      + "registry. Soyeht has not checked them."
  }

  public static func statusReason(for harness: HarnessInfo) -> String {
    if let runner = missingRunner(for: harness) {
      return "Install \(runner), which this agent's adapter needs, then rescan."
    }
    let reason = harness.setupReason ?? fallbackReason(for: setupState(for: harness))
    return switch reason {
    case .never_started: "Installed; this agent has not been started yet. You can start it now."
    case .executable_missing: "Executable not found on the engine's launch PATH."
    case .registry_package_unverified: downloadNotice(for: harness)
    case .authentication_required: "This agent requires sign-in before it can start."
    case .session_failed: "The agent started, but its session failed. Try starting it again."
    case .launch_failed: "The agent could not start. Check its installation and try again."
    case .environment_unavailable: "The engine could not read the launch environment."
    case .unknown:
      "The engine reports a problem this version of Soyeht does not know. Update Soyeht."
    case nil: "An agent session opened successfully."
    }
  }

  /// The line a harness picker shows above the model choices: why the harness needs attention,
  /// and nothing for a ready one, whose "opened successfully" is no news while choosing a model.
  public static func pickerNotice(for harness: HarnessInfo) -> String? {
    setupState(for: harness) == .ready ? nil : statusReason(for: harness)
  }

  /// The package a person acknowledges by starting `harness` from a picker that shows its notice
  /// (ADR 0143): the one the runner downloads unchecked. `nil` when the engine installs the
  /// package from its lockfile, or the harness downloads none. The engine starts an unchecked
  /// package only once this exact `name@version` was sent by a person.
  public static func acknowledgedPackage(for harness: HarnessInfo?) -> String? {
    guard let harness, harness.packageLocked != true else { return nil }
    return harness.package
  }

  /// When the agent itself is installed, its adapter package needs a runner on `PATH`.
  private static func missingRunner(for harness: HarnessInfo) -> String? {
    guard harness.installed == true, !harness.available,
      harness.setupReason == .executable_missing,
      let package = harness.package, !package.isEmpty
    else { return nil }
    return package.contains("==") ? "uv" : "Node.js"
  }

  private static func fallbackReason(for state: HarnessSetupState) -> HarnessSetupReason? {
    switch state {
    case .ready: nil
    case .not_checked: .never_started
    case .sign_in: .authentication_required
    case .check_setup, .unknown: .launch_failed
    case .not_installed: .executable_missing
    }
  }

  private static func ordered(_ lhs: HarnessInfo, _ rhs: HarnessInfo) -> Bool {
    let leftName = lhs.name.lowercased()
    let rightName = rhs.name.lowercased()
    return leftName == rightName ? lhs.id < rhs.id : leftName < rightName
  }
}

extension EngineClient {
  func loadPreferredHarness() async throws {
    let result = try await request(
      .settingsGet, .encoded(SettingsGetParams(key: Setting.harnessPreferredId))
    ).decoded(SettingsGetResult.self)
    preferredHarnessId = result.value.string.flatMap { $0.isEmpty ? nil : $0 }
  }

  public func setPreferredHarness(_ harnessId: String) async throws {
    let result = try await mutation(
      .settingsSet,
      SettingsSetParams(
        key: Setting.harnessPreferredId, value: .string(harnessId),
        idempotencyKey: UUID().uuidString)
    ).decoded(SettingsSetResult.self)
    preferredHarnessId = result.value.string.flatMap { $0.isEmpty ? nil : $0 }
  }

  func applySettingsChanged(_ event: SettingsChangedEvent) {
    if applyDefaultPermissionModeChanged(event) || power.applySettingsChanged(event) { return }
    guard event.key == Setting.harnessPreferredId else { return }
    preferredHarnessId = event.value.string.flatMap { $0.isEmpty ? nil : $0 }
  }
}

extension EngineClient {
  public func harness(id: String) -> HarnessInfo? { harnesses.first { $0.id == id } }

  /// The effort selector of a harness's catalogue, if it has one.
  public func effortOption(harness id: String) -> ConfigOption? {
    agentCatalogues[id]?.options.first(where: \.isEffort)
  }
}
