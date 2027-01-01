import SoyehtProtocol
import Testing

@testable import SoyehtClient

private func modeOption(
  current: String, _ choices: [(String, String, String?)], id: String = "mode"
) -> ConfigOption {
  ConfigOption(
    id: id, name: "Mode", category: "mode", type: .select, currentValue: .v0(current),
    options: choices.map { ConfigChoice(value: $0.0, name: $0.1, kind: $0.2) })
}

private let codex: [(String, String, String?)] = [
  ("read-only", "Ask for approval", "standard"),
  ("agent", "Approve for me", "auto_review"),
  ("agent-full-access", "Full access", "full_access"),
]

private let claude: [(String, String, String?)] = [
  ("default", "Manual", "standard"),
  ("acceptEdits", "Accept edits", "standard"),
  ("plan", "Plan", "plan"),
  ("auto", "Auto", "auto_review"),
  ("bypassPermissions", "Bypass permissions", "full_access"),
]

@Test func shiftTabCyclesAnnouncedModesAndNeverReachesFullAccess() throws {
  func next(_ choices: [(String, String, String?)], from current: String) -> String? {
    AgentPermissionModes(options: [modeOption(current: current, choices)])?.nextInCycle?.id
  }
  #expect(next(codex, from: "read-only") == "agent")
  #expect(next(codex, from: "agent") == "read-only")
  #expect(next(codex, from: "agent-full-access") == "read-only")
  #expect(next(claude, from: "plan") == "auto")
  #expect(next(claude, from: "auto") == "default")
  #expect(next(claude, from: "unannounced") == "default")
  #expect(next([("only", "Only", "standard"), ("all", "All", "full_access")], from: "only") == nil)
}

@Test func menuShowsHarnessNamesAndHoldsThePendingModeApart() throws {
  let option = modeOption(current: "agent", codex)
  let pending = ConfigOperation(
    operationId: "operation", configId: "mode", value: .v0("read-only"), startedAt: "now")
  let modes = try #require(AgentPermissionModes(options: [option], operation: pending))
  #expect(modes.modes.map(\.name) == ["Ask for approval", "Approve for me", "Full access"])
  #expect(modes.modes.map(\.fullAccess) == [false, false, true])
  #expect(modes.currentMode?.name == "Approve for me")
  #expect(modes.pendingMode?.name == "Ask for approval")
  #expect(modes.nextInCycle == nil)
  #expect(!modes.canSelect("read-only"))
  #expect(!modes.canSelect("agent"))
  #expect(!modes.canSelect("agent-full-access"))
  let model = ConfigOperation(
    operationId: "operation", configId: "model", value: .v0("other"), startedAt: "now")
  let idle = try #require(AgentPermissionModes(options: [option], operation: model))
  #expect(idle.pending == nil)
  #expect(idle.canSelect("read-only"))
  #expect(!idle.canSelect("agent"))
  #expect(!idle.canSelect("unknown"))
}

@Test func onlyTheHarnessModeSelectorBecomesTheModeMenu() {
  let model = ConfigOption(
    id: "model", name: "Model", category: "model", type: .select, currentValue: .v0("a"),
    options: [ConfigChoice(value: "a", name: "A")])
  #expect(AgentPermissionModes(options: [model]) == nil)
  #expect(AgentPermissionModes(options: [model, modeOption(current: "auto", claude)]) != nil)
  let modes = AgentPermissionModes(options: [modeOption(current: "auto", claude)])
  #expect(
    PermissionModeChoices.title(modes: modes, selection: nil, preferred: "acceptEdits")
      == "Accept edits")
  #expect(
    PermissionModeChoices.title(modes: modes, selection: "plan", preferred: "acceptEdits")
      == "Plan")
  #expect(
    PermissionModeChoices.title(modes: nil, selection: nil, preferred: "acceptEdits")
      == "acceptEdits")
  #expect(
    PermissionModeChoices.title(modes: nil, selection: "bypassPermissions", preferred: nil)
      == "bypassPermissions")
  #expect(
    PermissionModeChoices.title(modes: nil, selection: nil, preferred: nil) == "Agent default")
  #expect(PermissionModeChoices.effectiveSelection(nil, preferred: "acceptEdits") == "acceptEdits")
  #expect(PermissionModeChoices.effectiveSelection("plan", preferred: "acceptEdits") == "plan")
  #expect(
    PermissionModeChoices.defaultTitle(modes: modes, preferred: "acceptEdits")
      == "Default (Accept edits)")
  #expect(PermissionModeChoices.defaultTitle(modes: modes, preferred: nil) == "Agent default")
  #expect(
    PermissionModeChoices.defaultTitle(modes: nil, preferred: "acceptEdits")
      == "Default (acceptEdits)")
  #expect(PermissionModeChoices.defaultTitle(modes: nil, preferred: nil) == "Agent default")
}

@MainActor @Test func setPermissionModeRefusesWhileBusyOrSwitching() async throws {
  let client = EngineClient(socket: "/tmp/sn-mode-busy/engine.sock")
  client.connected = true
  let paneId = "pane-mode-busy"
  func setPane(operation: ConfigOperation?) {
    let agent = AgentSession(
      harness: "alpha", version: "1", fingerprint: "f",
      options: [modeOption(current: "read-only", codex)], authMethods: [],
      operation: operation, queue: [], draft: false, role: .worker)
    client.upsertPane(
      Pane(
        paneId: paneId, workspaceId: "w", name: "Alpha", cwd: "/tmp", mode: .agent,
        state: .idle, source: .protocol, confidence: 1, phrase: "", generation: 1,
        cols: 80, rows: 24, record: true, agent: agent))
  }
  var sent = 0
  client.requestStub = { _, _ in
    sent += 1
    return .object([:])
  }
  let modelOp = ConfigOperation(
    operationId: "op", configId: "model", value: .v0("other"), startedAt: "now")
  setPane(operation: modelOp)
  #expect(!client.canConfigureAgent(paneId))
  client.setPermissionMode(paneId, to: "agent")

  setPane(operation: nil)
  client.agentPanes[paneId] = AgentPaneView()
  client.agentPanes[paneId]?.harnessSwitch = AgentHarnessSwitchView(
    fromHarness: "alpha", toHarness: "beta", phase: .switching)
  #expect(!client.canConfigureAgent(paneId))
  client.setPermissionMode(paneId, to: "agent")

  client.agentPanes[paneId]?.harnessSwitch = nil
  client.connected = false
  #expect(!client.canConfigureAgent(paneId))
  client.setPermissionMode(paneId, to: "agent")
  #expect(sent == 0)

  client.connected = true
  #expect(client.canConfigureAgent(paneId))
  client.setPermissionMode(paneId, to: "agent")
  try await waitUntil { sent == 1 }
}

@MainActor @Test func inFlightDefaultModeRefreshDoesNotOverwriteNewerChange() async throws {
  let client = EngineClient(socket: "/tmp/sn-default-mode-race/engine.sock")
  client.connected = true
  client.harnesses = [
    HarnessInfo(
      id: "alpha", name: "Alpha", available: true, capabilities: [], options: [],
      authMethods: [], source: .built_in, setupState: .ready)
  ]
  let gate = HeldGate()
  var started = false
  let key = Setting.harnessDefaultModeKey("alpha")
  client.requestStub = { method, _ in
    guard method == .settingsGet else { throw ClientFailure.invalidFrame }
    started = true
    await gate.wait()
    return try .encoded(SettingsGetResult(key: key, value: .string("read-only")))
  }
  let refresh = client.refreshDefaultPermissionModes()
  try await waitUntil { started }
  let applied = client.applyDefaultPermissionModeChanged(
    SettingsChangedEvent(
      eventId: "1", at: "now", key: key, value: .string("agent-full-access")))
  #expect(applied)
  #expect(client.defaultPermissionMode(harness: "alpha") == "agent-full-access")
  await gate.open()
  await refresh.value
  #expect(client.defaultPermissionMode(harness: "alpha") == "agent-full-access")
}
