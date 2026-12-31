import SoyehtProtocol
import Testing

@testable import SoyehtClient

@Test func installedReadyHarnessSortsBeforeEveryUnavailableEntry() throws {
  let unavailable = (0..<41).map { index in
    harness(id: "registry.agent-\(index)", name: "Agent \(index)", state: .not_installed)
  }
  let owned = harness(id: "registry.owned", name: "Owned agent", state: .ready)

  let sections = HarnessPickerModel.sections(unavailable + [owned])
  let ordered = sections.flatMap(\.items)

  #expect(ordered.count == 42)
  #expect(ordered.first?.id == owned.id)
  #expect(sections.first?.group == .ready)
  #expect(sections.last?.group == .unavailable)
  #expect(HarnessPickerModel.defaultHarness(in: unavailable + [owned])?.id == owned.id)
}

@Test func layoutLeadsWithInstalledHarnessesAndCollapsesTheRestInStableOrder() {
  let ready = harness(id: "registry.codex-acp", name: "Codex", state: .ready, installed: true)
  let notChecked = harness(id: "local.tool", name: "Tool", state: .not_checked, installed: true)
  let legacyInstalled = harness(id: "legacy", name: "Legacy", state: .sign_in)
  let runner = harness(
    id: "registry.runner", name: "Runner", state: .not_checked, installed: false)
  let missingB = harness(id: "registry.b", name: "Beta", state: .not_installed)
  let missingA = harness(id: "registry.a", name: "alpha", state: .not_installed)
  let catalogue = [missingB, runner, missingA, legacyInstalled, notChecked, ready]

  let layout = HarnessPickerModel.layout(catalogue)

  #expect(layout.sections.map(\.group) == [.ready, .signIn])
  #expect(
    layout.sections.flatMap(\.items).map(\.id) == [ready.id, notChecked.id, legacyInstalled.id])
  // Found on this machine and not started yet reads as ready, as in the setup checklist.
  #expect(HarnessPickerModel.statusLabel(for: notChecked) == "Installed")
  #expect(HarnessPickerModel.statusLabel(for: ready) == "Ready")
  #expect(HarnessPickerModel.statusLabel(for: runner) == "Not checked")
  // Not-installed entries follow the readiness groups, then case-insensitive name.
  #expect(layout.more.map(\.id) == [runner.id, missingA.id, missingB.id])
  #expect(HarnessPickerModel.layout(catalogue.reversed()).more.map(\.id) == layout.more.map(\.id))
  #expect(HarnessPickerModel.layout(catalogue, query: "beta").sections.isEmpty)
  #expect(HarnessPickerModel.layout(catalogue, query: "beta").more.map(\.id) == [missingB.id])
  #expect(
    HarnessPickerModel.contentState(harnesses: [missingA], query: "", loading: false) == .results)
}

@Test func searchNarrowsFortyTwoHarnessesByNameSubstringWithoutHidingTheCatalogue() throws {
  let catalogue =
    (0..<41).map { index in
      harness(id: "registry.agent-\(index)", name: "Agent \(index)", state: .not_installed)
    } + [harness(id: "registry.target", name: "Distinct Target", state: .ready)]

  let all = HarnessPickerModel.sections(catalogue).flatMap(\.items)
  let match = HarnessPickerModel.sections(catalogue, query: "tinct tar").flatMap(\.items)

  #expect(all.count == 42)
  #expect(match.map(\.id) == ["registry.target"])
}

@Test func setupStatesStayLegibleAndOnlyObservedReadyGetsAutomaticDefault() throws {
  let signIn = harness(id: "sign-in", name: "Sign in", state: .sign_in)
  let check = harness(id: "check", name: "Check", state: .check_setup)
  let unavailable = harness(id: "missing", name: "Missing", state: .not_installed)

  #expect(HarnessPickerModel.statusLabel(for: signIn) == "Sign in")
  #expect(HarnessPickerModel.statusLabel(for: check) == "Check setup")
  #expect(HarnessPickerModel.statusLabel(for: unavailable) == "Not installed")
  #expect(HarnessPickerModel.defaultHarness(in: [unavailable, check]) == nil)
  #expect(HarnessPickerModel.defaultHarness(in: [unavailable]) == nil)
  #expect(
    HarnessPickerModel.defaultHarness(in: [check, unavailable], preferredId: check.id)?.id
      == check.id)
}

@Test func verifiedReadyOutranksUnverifiedRegistryAdapters() throws {
  let runnerBackedStrangers = (0..<26).map { index in
    harness(
      id: "registry.runner-\(index)", name: "Agent \(index)", state: .not_checked,
      installed: false)
  }
  let codex = harness(
    id: "registry.codex-acp", name: "Codex", state: .ready, installed: true)

  let sections = HarnessPickerModel.sections(runnerBackedStrangers + [codex])
  let ordered = sections.flatMap(\.items)

  #expect(ordered.count == 27)
  #expect(ordered.first?.id == codex.id)
  #expect(sections.first?.group == .ready)
  #expect(sections.last?.group == .notChecked)
  #expect(HarnessPickerModel.defaultHarness(in: runnerBackedStrangers + [codex])?.id == codex.id)
}

@Test func readinessOrderingAndLastSuccessfulSessionChooseDefault() {
  var older = harness(id: "older", name: "A", state: .ready)
  older.lastReadyAtMs = "100"
  var newer = harness(id: "newer", name: "B", state: .ready)
  newer.lastReadyAtMs = "200"
  let unknown = harness(id: "unknown", name: "C", state: .not_checked)
  let login = harness(id: "login", name: "D", state: .sign_in)
  let failed = harness(id: "failed", name: "E", state: .check_setup)
  let missing = harness(id: "missing", name: "F", state: .not_installed)

  #expect(
    HarnessPickerModel.sections([missing, failed, login, unknown, newer, older])
      .map(\.group) == [.ready, .signIn, .checkSetup, .unavailable])
  #expect(HarnessPickerModel.defaultHarness(in: [older, newer])?.id == newer.id)
  #expect(
    HarnessPickerModel.defaultHarness(in: [older, newer], preferredId: older.id)?.id == older.id)
  #expect(HarnessPickerModel.statusLabel(for: unknown) == "Installed")
  #expect(HarnessPickerModel.statusReason(for: unknown).contains("not been started"))
  // Without a choice, a session that opened outranks one nobody opened; one found harness alone
  // is preselected, and two that never started are left to the person.
  #expect(HarnessPickerModel.defaultHarness(in: [unknown])?.id == unknown.id)
  #expect(HarnessPickerModel.defaultHarness(in: [unknown, login, missing])?.id == unknown.id)
  let other = harness(id: "other", name: "G", state: .not_checked)
  #expect(HarnessPickerModel.defaultHarness(in: [unknown, other, missing]) == nil)
  #expect(HarnessPickerModel.defaultHarness(in: [unknown, newer])?.id == newer.id)
}

@MainActor @Test func engineSettingEventUpdatesSharedPreferenceForMacAndPhonePickers() {
  let client = EngineClient(socket: "/tmp/sn-harness-preference.sock")
  let ready = harness(id: "ready", name: "Ready", state: .ready)
  let chosen = harness(id: "chosen", name: "Chosen", state: .not_checked)
  #expect(HarnessPickerModel.defaultHarness(in: [ready, chosen])?.id == ready.id)
  client.applySettingsChanged(
    SettingsChangedEvent(
      eventId: "1", at: "2026-09-25T00:00:00Z",
      key: Setting.harnessPreferredId, value: .string(chosen.id)))
  #expect(client.preferredHarnessId == chosen.id)
  #expect(
    HarnessPickerModel.defaultHarness(
      in: [ready, chosen], preferredId: client.preferredHarnessId)?.id == chosen.id)
}

@Test func fetchedPickerStatesNeverDescribeLoadingAsAnEmptySearch() {
  let owned = harness(id: "registry.owned", name: "Owned agent", state: .ready)

  #expect(
    HarnessPickerModel.contentState(harnesses: [], query: "", loading: true) == .loading)
  #expect(
    HarnessPickerModel.contentState(harnesses: [], query: "", loading: false)
      == .emptyCatalogue)
  #expect(
    HarnessPickerModel.contentState(harnesses: [owned], query: "missing", loading: false)
      == .noMatches)
  #expect(
    HarnessPickerModel.contentState(harnesses: [owned], query: "", loading: false) == .results)

  #expect(HarnessPickerModel.modelContentState(catalogue: nil, loading: true) == .loading)
  #expect(HarnessPickerModel.modelContentState(catalogue: nil, loading: false) == .unavailable)
  #expect(
    HarnessPickerModel.modelContentState(catalogue: AgentCatalogue(), loading: false) == .empty)
  #expect(
    HarnessPickerModel.modelContentState(
      catalogue: AgentCatalogue(
        models: [ModelInfo(id: "model", name: "Model")]), loading: false)
      == .results)
  #expect(HarnessPickerModel.matches(owned, query: "owned"))
  #expect(!HarnessPickerModel.matches(owned, query: "another"))
}

@Test func observedModelRefusalStaysVisibleWithoutHidingTheChoice() {
  let refused = ModelInfo(
    id: "model-a", name: "Model A",
    observedRefusal: ModelRefusal(reason: "Model is disabled", observedAt: "2026-09-15T21:00:00Z"))

  #expect(HarnessPickerModel.modelLabel(for: refused) == "Model A — refused")
  #expect(HarnessPickerModel.modelRefusalReason(for: refused) == "Model is disabled")
  #expect(
    HarnessPickerModel.modelLabel(for: ModelInfo(id: "model-b", name: "Model B")) == "Model B")
}

private func harness(
  id: String, name: String, state: HarnessSetupState, installed: Bool? = nil
) -> HarnessInfo {
  HarnessInfo(
    id: id, name: name, available: state != .not_installed, installed: installed, capabilities: [],
    options: [], authMethods: [], source: .built_in, setupState: state,
    setupReason: installed == false ? .registry_package_unverified : nil)
}

@Test func aPickerChoosesAgainWhenAHarnessChangesStatus() {
  let signIn = harness(id: "tool", name: "Tool", state: .sign_in)
  let ready = harness(id: "tool", name: "Tool", state: .ready)
  #expect(
    HarnessPickerModel.availabilityKeys([signIn]) != HarnessPickerModel.availabilityKeys([ready]))
  #expect(HarnessPickerModel.availabilityKeys([signIn]).count == 1)
}

@Test func moreHarnessesOpenOnRequestWhileSearchingOrWhenTheChoiceLivesThere() {
  let ready = harness(id: "ready", name: "Ready", state: .ready, installed: true)
  let missing = harness(id: "missing", name: "Missing", state: .not_installed)
  let layout = HarnessPickerModel.layout([ready, missing])
  func expanded(requested: Bool = false, query: String = "", selected: String = "") -> Bool {
    HarnessPickerModel.moreExpanded(
      requested: requested, query: query, layout: layout, selectedId: selected)
  }

  #expect(!expanded())
  #expect(expanded(requested: true))
  #expect(expanded(query: " x "))
  #expect(!expanded(query: "   "))
  #expect(expanded(selected: "missing"))
  #expect(
    HarnessPickerModel.moreExpanded(
      requested: false, query: "", layout: HarnessPickerModel.layout([missing]), selectedId: ""))
  #expect(!HarnessPickerModel.moreForcedExpanded(query: "", layout: layout, selectedId: ""))
  #expect(
    !HarnessPickerModel.moreForcedExpanded(query: "   ", layout: layout, selectedId: "ready"))
  #expect(HarnessPickerModel.moreForcedExpanded(query: " x ", layout: layout, selectedId: ""))
  #expect(HarnessPickerModel.moreForcedExpanded(query: "", layout: layout, selectedId: "missing"))
  #expect(
    HarnessPickerModel.moreForcedExpanded(
      query: "", layout: HarnessPickerModel.layout([missing]), selectedId: ""))
}

@Test func everySetupStateHasItsOwnSymbol() {
  let symbols = HarnessSetupState.allCases.map(HarnessPickerModel.statusSymbol)
  #expect(Set(symbols).count == HarnessSetupState.allCases.count)
}

@Test func anInstalledAdapterNamesItsMissingRunner() {
  func adapter(
    package: String?, installed: Bool = true, reason: HarnessSetupReason = .executable_missing
  ) -> HarnessInfo {
    HarnessInfo(
      id: "registry.agent", name: "Agent", available: false, installed: installed,
      capabilities: [], options: [], authMethods: [], source: .built_in,
      setupState: .not_installed, setupReason: reason, package: package)
  }

  let node = adapter(package: "adapter@1.0.0")
  #expect(HarnessPickerModel.statusLabel(for: node) == "Needs Node.js")
  #expect(
    HarnessPickerModel.statusReason(for: node)
      == "Install Node.js, which this agent's adapter needs, then rescan.")
  #expect(HarnessPickerModel.pickerNotice(for: node) == HarnessPickerModel.statusReason(for: node))

  let python = adapter(package: "adapter==1.0.0")
  #expect(HarnessPickerModel.statusLabel(for: python) == "Needs uv")
  #expect(
    HarnessPickerModel.statusReason(for: python)
      == "Install uv, which this agent's adapter needs, then rescan.")

  #expect(
    HarnessPickerModel.statusLabel(for: adapter(package: "adapter@1.0.0", installed: false))
      == "Not installed")
  #expect(
    HarnessPickerModel.statusLabel(
      for: adapter(package: "adapter@1.0.0", reason: .environment_unavailable)) == "Not installed")
}

@Test func resolvedSelectionPicksDefaultOnceAvailableAndKeepsValidChoice() {
  let first = harness(id: "first", name: "First", state: .ready)
  let second = harness(id: "second", name: "Second", state: .ready)

  #expect(HarnessPickerModel.resolvedSelection("", in: []) == "")
  #expect(HarnessPickerModel.resolvedSelection("", in: [first]) == first.id)
  #expect(HarnessPickerModel.resolvedSelection("stale", in: [first]) == first.id)
  #expect(
    HarnessPickerModel.resolvedSelection(
      second.id, in: [first, second], preferredId: first.id) == second.id)
  #expect(
    HarnessPickerModel.resolvedSelection(
      "gone", in: [first, second], preferredId: second.id) == second.id)
}
