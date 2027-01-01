import SoyehtProtocol
import Testing

@testable import SoyehtClient

@Test func switchSectionsLeaveOutTheRunningHarnessAndKeepPickerOrder() {
  let claude = switchHarness(id: "registry.claude-acp", name: "Claude Code", state: .ready)
  let codex = switchHarness(id: "registry.codex-acp", name: "Codex", state: .ready)
  let gemini = switchHarness(id: "registry.gemini", name: "Gemini", state: .sign_in)
  let missing = switchHarness(id: "registry.missing", name: "Absent", state: .not_installed)

  let layout = HarnessSwitchModel.layout(
    [missing, gemini, codex, claude], current: claude.id)

  #expect(layout.sections.map(\.group) == [.ready, .signIn])
  #expect(layout.sections.flatMap(\.items).map(\.id) == [codex.id, gemini.id])
  #expect(layout.more.map(\.id) == [missing.id])
  #expect(
    HarnessSwitchModel.layout([claude, codex], current: claude.id, query: "clau").isEmpty)
}

/// The switch menu of a 41-entry registry catalogue: the two installed harnesses lead,
/// and the rest wait under "More agents" in a stable order.
@Test func switchMenuCollapsesTheUninstalledCatalogueUnderMoreHarnesses() {
  let claude = switchHarness(id: "registry.claude-acp", name: "Claude", state: .ready)
  let codex = switchHarness(id: "registry.codex-acp", name: "Codex", state: .ready)
  let missing = (0..<39).map { index in
    switchHarness(id: "registry.agent-\(index)", name: "Agent \(index)", state: .not_installed)
  }
  let catalogue = missing + [codex, claude]

  let layout = HarnessSwitchModel.layout(catalogue, current: claude.id)

  #expect(layout.sections.flatMap(\.items).map(\.id) == [codex.id])
  #expect(layout.more.count == 39)
  #expect(layout.more.allSatisfy { !HarnessPickerModel.isInstalled($0) })
  #expect(
    HarnessSwitchModel.layout(catalogue.reversed(), current: claude.id).more.map(\.id)
      == layout.more.map(\.id))
  #expect(HarnessPickerLayout.moreTitle == "More agents")
}

@Test func switchDefaultTargetNeverPicksTheRunningHarness() {
  let claude = switchHarness(id: "claude", name: "Claude Code", state: .ready)
  let codex = switchHarness(id: "codex", name: "Codex", state: .ready)

  #expect(
    HarnessSwitchModel.defaultTarget(
      in: [claude, codex], current: claude.id, preferredId: claude.id)?.id == codex.id)
  #expect(
    HarnessSwitchModel.defaultTarget(in: [claude], current: claude.id, preferredId: nil)
      == nil)
}

@Test func switchLabelsNameTheTarget() {
  let codex = switchHarness(id: "codex", name: "Codex", state: .ready)

  #expect(HarnessSwitchModel.actionLabel(for: codex) == "Restart conversation with Codex")
  #expect(HarnessSwitchModel.actionLabel(for: nil) == "Choose another agent")
  #expect(HarnessSwitchModel.readableName(ofHarnessId: "custom.gone") == "Gone")
}

/// The phase of a switch that `contracts/vectors/harness-switch.json` names.
func switchPhase(_ name: String?) -> AgentHarnessSwitchView.Phase? {
  switch name {
  case "switching": .switching
  case "restarted": .restarted
  case "failed": .failed
  default: nil
  }
}

@Test func switchIsAllowedWhereTheVectorSaysItIs() throws {
  let configuring = agentSession(
    operation: ConfigOperation(
      operationId: "op", configId: "model", value: .v0("fast"), startedAt: "now"))
  for item in ContractVector.cases(try ContractVector.load("harness-switch"), "canSwitch") {
    let agent: AgentSession? =
      switch item["agent"].string {
      case "none": nil
      case "idle": agentSession(operation: nil)
      case "configuring": configuring
      default: nil
      }
    #expect(["none", "idle", "configuring"].contains(item["agent"].string ?? ""))
    let phase = switchPhase(item["switch"].string)
    #expect(item["switch"] == .null || phase != nil, "an unknown switch phase")
    let state = phase.map {
      AgentHarnessSwitchView(fromHarness: "first", toHarness: "second", phase: $0)
    }
    #expect(
      HarnessSwitchModel.canSwitch(
        connected: item["connected"].bool == true, agent: agent, switchState: state)
        == item["canSwitch"].bool,
      "\(item["name"].string ?? "")")
  }
}

@MainActor @Test func switchRunReportsTheNewHarnessOrTheEngineReason() async {
  let codex = switchHarness(id: "codex", name: "Codex", state: .ready)
  let switched = await HarnessSwitchModel.run(target: codex) {
    PaneHarnessSwitchResult(
      paneId: "pane", fromHarness: "claude", toHarness: "codex", newSessionId: "s2",
      markerSeq: "7")
  }
  let refused = await HarnessSwitchModel.run(target: codex) {
    throw ClientFailure.remote("busy", "The pane is already switching.")
  }

  #expect(switched == .switched(toHarness: "codex"))
  #expect(refused == .failed("The pane is already switching."))
}

@MainActor @Test func switchRunRefusesAnUnavailableHarnessWithoutCallingTheEngine() async {
  let missing = switchHarness(id: "missing", name: "Missing", state: .not_installed)
  var called = false

  let outcome = await HarnessSwitchModel.run(target: missing) {
    called = true
    throw ClientFailure.disconnected
  }

  #expect(outcome == .unavailable)
  #expect(!called)
}

@MainActor @Test func clientBlocksSwitchingAPaneWhoseSwitchIsRunning() {
  let client = EngineClient(socket: "/tmp/harness-switch.sock")
  #expect(!client.canSwitchAgentHarness("pane"))
  client.agentPanes["pane"] = AgentPaneView()
  client.agentPanes["pane"]?.harnessSwitch = AgentHarnessSwitchView(
    fromHarness: "claude", toHarness: "codex", phase: .switching)
  #expect(HarnessSwitchModel.isSwitching(client.agentPanes["pane"]?.harnessSwitch))
}

@Test func agentComposerHarnessControlIsNamedAfterTheRunningHarness() {
  let claude = switchHarness(id: "registry.claude-acp", name: "Claude Agent", state: .ready)
  let codex = switchHarness(id: "registry.codex-acp", name: "Codex", state: .ready)
  let control = HarnessSwitchModel.control(
    current: claude.id, switchState: nil, harnesses: [claude, codex], paneName: "Reviewer")

  #expect(control.title == "Claude")
  #expect(!control.busy)
  #expect(HarnessSwitchControl.accessibilityLabel == "Switch harness")
  #expect(control.help == "Switch harness (running Claude)")
}

@Test func harnessControlNamesTheTargetWhileASwitchRuns() {
  let claude = switchHarness(id: "registry.claude-acp", name: "Claude Agent", state: .ready)
  let codex = switchHarness(id: "registry.codex-acp", name: "Codex", state: .ready)
  let switching = AgentHarnessSwitchView(
    fromHarness: claude.id, toHarness: codex.id, phase: .switching)

  let running = HarnessSwitchModel.control(
    current: claude.id, switchState: switching, harnesses: [claude, codex],
    paneName: "Claude")
  #expect(running == HarnessSwitchControl(title: "Codex", busy: true))
  let requested = HarnessSwitchModel.control(
    current: claude.id, switchState: nil, requested: codex.id, harnesses: [claude, codex],
    paneName: "Claude")
  #expect(requested == HarnessSwitchControl(title: "Codex", busy: true))
  let ended = AgentHarnessSwitchView(
    fromHarness: claude.id, toHarness: codex.id, phase: .restarted)
  let requestedAfter = HarnessSwitchModel.control(
    current: codex.id, switchState: ended, requested: claude.id, harnesses: [claude, codex],
    paneName: "Codex")
  #expect(requestedAfter == HarnessSwitchControl(title: "Claude", busy: true))
}

/// VM1 regression: a pane launched as "registry.claude-acp" showed "registry.cla… ▾".
@Test func registryClaudePaneReadsClaudeAndNeverItsLaunchId() {
  let claude = switchHarness(id: "registry.claude-acp", name: "Claude", state: .ready)
  let codex = switchHarness(id: "registry.codex-acp", name: "Codex", state: .ready)

  // Catalogue loaded: the engine's display name from harness.list.
  #expect(
    HarnessSwitchModel.control(
      current: "registry.claude-acp", switchState: nil, harnesses: [claude, codex],
      paneName: "Reviewer"
    ).title == "Claude")
  // Catalogue not loaded yet: the pane's display name.
  #expect(
    HarnessSwitchModel.control(
      current: "registry.claude-acp", switchState: nil, harnesses: [], paneName: "Claude"
    ).title == "Claude")
  // Neither: a name read from the identifier, never the identifier itself.
  for paneName in [nil, "", "  "] as [String?] {
    #expect(
      HarnessSwitchModel.control(
        current: "registry.claude-acp", switchState: nil, harnesses: [], paneName: paneName
      ).title == "Claude")
  }
  let target = HarnessSwitchModel.control(
    current: "registry.claude-acp", switchState: nil, requested: "registry.codex-acp",
    harnesses: [], paneName: "Claude")
  #expect(target.title == "Codex")
  #expect(HarnessSwitchModel.readableName(ofHarnessId: "local.my_tool") == "My Tool")
  for id in ["registry.claude-acp", "registry.codex-acp", "local.tool"] {
    let title = HarnessSwitchModel.control(
      current: id, switchState: nil, harnesses: [], paneName: nil
    ).title
    #expect(!title.contains("registry.") && !title.contains("local.") && title != id)
  }
}

@Test func harnessShortNameDropsOnlyTheAdapterSuffix() {
  #expect(HarnessSwitchModel.shortName("Claude Agent") == "Claude")
  #expect(HarnessSwitchModel.shortName("Codex") == "Codex")
  #expect(HarnessSwitchModel.shortName(" Agent") == "Agent")
  #expect(HarnessSwitchModel.shortName("Test agent") == "Test agent")
}

@Test func paneHeaderIconsAreNamedAndLoopNoLongerLooksLikeSwitching() {
  let agent = PaneHeaderControls(mode: .agent)
  #expect(agent.actions == [.loop, .tasks, .splitColumns, .splitRows, .close])
  for action in PaneHeaderAction.allCases {
    #expect(!action.title.isEmpty)
    #expect(!action.accessibilityIdentifier(paneId: "p").isEmpty)
  }
  #expect(!PaneHeaderAction.loop.systemImage.contains("arrow"))
  #expect(PaneHeaderAction.loop.systemImage != "repeat")

  let terminal = PaneHeaderControls(mode: .terminal)
  #expect(terminal.actions == [.tasks, .splitColumns, .splitRows, .close])
}

@Test func theHeaderDrawsSplitMoreAndCloseAndTheMenuHoldsTheRest() {
  let agent = PaneHeaderControls(mode: .agent)
  #expect(agent.overflow == [.loop, .splitRows, .tasks])
  #expect(PaneHeaderControls(mode: .terminal).overflow == [.splitRows, .tasks])
  #expect(PaneHeaderControls.inlineControlCount == 3)
  // Nothing is lost: the row's split and close and the menu hold every action.
  for mode in [PaneMode.agent, .terminal, .web] {
    let controls = PaneHeaderControls(mode: mode)
    #expect(
      Set(controls.overflow + [PaneHeaderControls.split, .close]) == Set(controls.actions))
  }
}

private func agentSession(operation: ConfigOperation?) -> AgentSession {
  AgentSession(
    harness: "claude", version: "1", fingerprint: "f", options: [], authMethods: [],
    operation: operation, queue: [], draft: false, role: .worker)
}

private func switchHarness(id: String, name: String, state: HarnessSetupState) -> HarnessInfo {
  HarnessInfo(
    id: id, name: name, available: state != .not_installed, capabilities: [], options: [],
    authMethods: [], source: .built_in, setupState: state)
}

@MainActor @Test func resetAndHarnessSwitchSucceedWhenTranscriptReloadFails() async throws {
  let client = EngineClient(socket: "/tmp/sn-reset-switch-reload/engine.sock")
  client.connected = true
  let paneId = "pane-agent"
  client.upsertPane(PaneLayoutFixture.pane(paneId, workspace: "w", mode: .agent))
  var resetSent = false
  client.requestStub = { method, _ in
    switch method {
    case .paneSessionReset:
      resetSent = true
      return .object([:])
    case .paneHarnessSwitch:
      return try .encoded(
        PaneHarnessSwitchResult(
          paneId: paneId, fromHarness: "claude", toHarness: "codex", newSessionId: "s2",
          markerSeq: "8"))
    case .paneTranscript, .paneQueueList:
      throw ClientFailure.requestTimeout(method.rawValue)
    default: throw ClientFailure.invalidFrame
    }
  }
  client.startConversationOver(paneId)
  try await waitUntil { resetSent && client.quietFailures >= 1 }
  #expect(client.problem == nil)

  let codex = switchHarness(id: "codex", name: "Codex", state: .ready)
  let outcome = await client.requestAgentHarnessSwitch(paneId, to: codex)
  #expect(outcome == .switched(toHarness: "codex"))
  #expect(client.problem == nil)
}

@MainActor @Test func switchGuardRejectsCurrentHarnessAndBusyPanes() {
  let client = EngineClient(socket: "/tmp/sn-switch-guard/engine.sock")
  client.connected = true
  let paneId = "pane-switch-guard"
  client.upsertPane(
    Pane(
      paneId: paneId, workspaceId: "w", name: "Alpha", cwd: "/tmp", mode: .agent,
      state: .idle, source: .protocol, confidence: 1, phrase: "", generation: 1,
      cols: 80, rows: 24, record: true, agent: agentSession(operation: nil)))
  #expect(client.canSwitchAgentHarness(paneId, to: "codex"))
  #expect(!client.canSwitchAgentHarness(paneId, to: "claude"))
  client.agentPanes[paneId] = AgentPaneView()
  client.agentPanes[paneId]?.harnessSwitch = AgentHarnessSwitchView(
    fromHarness: "claude", toHarness: "codex", phase: .switching)
  #expect(!client.canSwitchAgentHarness(paneId, to: "codex"))
}

@Test func switchDropsModelAndEffortRemovedByCatalogueRefresh() {
  let catalogue = AgentCatalogue(
    models: [ModelInfo(id: "m1", name: "Model 1")], options: [])
  let effort = ConfigOption(
    id: "effort", name: "Effort", category: "thought_level", type: .select,
    currentValue: .v0("high"), options: [ConfigChoice(value: "high", name: "High")])
  let kept = HarnessSwitchModel.validatedOptions(
    model: "m1", effort: "high", catalogue: catalogue, effortOption: effort)
  #expect(kept.model == "m1")
  #expect(kept.effort == "high")
  let stale = HarnessSwitchModel.validatedOptions(
    model: "m-old", effort: "xhigh", catalogue: catalogue, effortOption: effort)
  #expect(stale.model == nil)
  #expect(stale.effort == nil)
  let unloaded = HarnessSwitchModel.validatedOptions(
    model: "m1", effort: "high", catalogue: nil, effortOption: nil)
  #expect(unloaded.model == "m1")
  #expect(unloaded.effort == "high")
}
