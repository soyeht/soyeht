import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

@Test func lateCatalogRepliesCannotReplaceTheNewestRefresh() {
  #expect(AgentCatalogResponseOrder.accepts(request: 2, latest: 2))
  #expect(!AgentCatalogResponseOrder.accepts(request: 1, latest: 2))
}

@Test func agentStatusShowsSignInInsteadOfStartingWhenAuthenticationIsRequired() {
  #expect(
    AgentPaneStatusPresentation.title(
      state: .starting, needsAuthentication: true, hasSession: true) == "Sign in")
  #expect(
    AgentPaneStatusPresentation.title(
      state: .starting, needsAuthentication: false, hasSession: false)
      == "starting")
  #expect(
    AgentPaneStatusPresentation.title(
      state: .starting, needsAuthentication: false, hasSession: true) == "ready")
  #expect(
    AgentPaneStatusPresentation.title(
      state: .idle, needsAuthentication: false, hasSession: true) == "idle")
  // A switch of agent is starting, not ready, whatever the agent it leaves says.
  #expect(
    AgentPaneStatusPresentation.title(
      state: .starting, needsAuthentication: true, hasSession: true, switching: true)
      == "starting")
}

@Test func visibleAgentTranscriptHydrationIncludesNewlyShownPaneWithoutDuplicates() {
  func pane(_ id: String, mode: PaneMode, workspaceId: String = "workspace") -> Pane {
    Pane(
      paneId: id, workspaceId: workspaceId, name: id, cwd: "/tmp", mode: mode,
      state: .idle, source: .protocol, confidence: 1, phrase: "Ready", generation: 1,
      cols: 80, rows: 24, record: mode == .agent)
  }
  let panes = [
    pane("codex", mode: .agent), pane("opencode", mode: .agent),
    pane("shell", mode: .terminal),
    pane("other-workspace", mode: .agent, workspaceId: "another-workspace"),
  ]
  let split = [
    PresentedPane(paneId: "codex", isVisible: true),
    PresentedPane(paneId: "opencode", isVisible: true),
    PresentedPane(paneId: "shell", isVisible: true),
    PresentedPane(paneId: "codex", isVisible: true),
  ]
  #expect(
    AgentTranscriptHydrationPolicy.paneIdsToLoad(
      presented: split, panes: panes, hydrated: [], loading: []) == ["codex", "opencode"])

  // The companion tab stays mounted but hidden until selected.
  let tabs = [
    PresentedPane(paneId: "codex", isVisible: true),
    PresentedPane(paneId: "opencode", isVisible: false),
  ]
  #expect(
    AgentTranscriptHydrationPolicy.paneIdsToLoad(
      presented: tabs, panes: panes, hydrated: ["codex"], loading: []) == [])
  #expect(
    AgentTranscriptHydrationPolicy.paneIdsToLoad(
      presented: [PresentedPane(paneId: "opencode", isVisible: true)], panes: panes,
      hydrated: ["codex"], loading: []) == ["opencode"])
  #expect(
    AgentTranscriptHydrationPolicy.paneIdsToLoad(
      presented: split, panes: panes, hydrated: ["codex"], loading: ["opencode"]) == [])
  // A new connection has no hydrated IDs, so both visible transcripts reload.
  #expect(
    AgentTranscriptHydrationPolicy.paneIdsToLoad(
      presented: split, panes: panes, hydrated: [], loading: []) == ["codex", "opencode"])
}

@Test func hiddenAgentTabCatchesUpWithMessagesThatArrivedWhileHidden() {
  var follow = AgentConversationFollow()
  let shown = AgentConversationFollow.RevealKey(
    isVisible: true, permissionId: nil, elicitationId: nil)
  let hidden = AgentConversationFollow.RevealKey(
    isVisible: false, permissionId: nil, elicitationId: nil)
  let followsWhileVisible = follow.messagesChanged(isVisible: true, staysAtBottom: true)
  #expect(followsWhileVisible)
  #expect(!follow.scrollsOnReveal(shown))

  let followsWhileHidden = follow.messagesChanged(isVisible: false, staysAtBottom: true)
  #expect(!followsWhileHidden)
  #expect(!follow.scrollsOnReveal(hidden))
  #expect(follow.scrollsOnReveal(shown))
  follow.revealed()
  #expect(!follow.scrollsOnReveal(shown))
}

@Test func aPersonWhoScrolledUpIsNotTakenDownByWhatTheAgentAdds() {
  var follow = AgentConversationFollow()
  let whileReading = follow.messagesChanged(isVisible: true, staysAtBottom: false)
  let whileFollowing = follow.messagesChanged(isVisible: true, staysAtBottom: true)
  #expect(!whileReading)
  #expect(whileFollowing)
  // Nothing was missed: the person is looking at the transcript, where they chose to be.
  #expect(!follow.scrollsOnReveal(.init(isVisible: true, permissionId: nil, elicitationId: nil)))
}

@Test func aScrolledUpHiddenTabStaysWhereThePersonLeftItOnReturn() {
  var follow = AgentConversationFollow()
  let shown = AgentConversationFollow.RevealKey(
    isVisible: true, permissionId: nil, elicitationId: nil)

  let scrollsNow = follow.messagesChanged(isVisible: false, staysAtBottom: false)
  #expect(!scrollsNow)
  #expect(!follow.scrollsOnReveal(shown))
}

@Test func revealFollowsEachPendingRequestEvenWhenAnotherStaysPending() {
  let follow = AgentConversationFollow()
  let permission = AgentConversationFollow.RevealKey(
    isVisible: true, permissionId: "permission", elicitationId: nil)
  let firstQuestion = AgentConversationFollow.RevealKey(
    isVisible: true, permissionId: "permission", elicitationId: "question-1")
  let secondQuestion = AgentConversationFollow.RevealKey(
    isVisible: true, permissionId: "permission", elicitationId: "question-2")
  #expect(firstQuestion != permission)
  #expect(secondQuestion != firstQuestion)
  #expect(follow.scrollsOnReveal(secondQuestion))
  #expect(
    !follow.scrollsOnReveal(
      AgentConversationFollow.RevealKey(
        isVisible: false, permissionId: "permission", elicitationId: "question-2")))
}

@MainActor @Test func agentReplicaAppliesAnUpdateThatNamesWhoCausedIt() throws {
  let client = EngineClient(socket: "/tmp/sn-agent-replica-actor/engine.sock")
  let closer = Actor(role: .human_local, client: "mac")
  let update = PaneUpdateEvent.v0(
    AgentMessageUpdate(
      eventId: "1", at: "2026-09-11T00:00:00Z", actor: closer, paneId: "pane-agent",
      kind: .agent_message_chunk, generation: 1, seq: "7", localId: "message-1",
      text: "last words", complete: true))
  let wire = try JSONDecoder().decode(JsonValue.self, from: JSONEncoder().encode(update))
  #expect(wire["actor"]["role"].string == "human_local")
  try client.applyAgentEvent(.paneUpdate, wire)
  #expect(client.agentPanes["pane-agent"]?.messages.first?.text == "last words")
}

/// The line of a configuration change is the engine's, live and read back: one row, its words.
@MainActor @Test func aConfigurationChangeIsOneLineInTheEnginesWords() throws {
  let client = EngineClient(socket: "/tmp/sn-agent-replica-config/engine.sock")
  let line = "Agent updated its configuration"
  func apply(text: String?) throws {
    let update = PaneUpdateEvent.v7(
      ConfigOptionUpdate(
        eventId: "1", at: "2026-09-11T00:00:00Z", paneId: "pane-agent",
        kind: .config_option_update, generation: 1, seq: "3", localId: "change-1", options: [],
        text: text))
    try client.applyAgentEvent(
      .paneUpdate,
      JSONDecoder().decode(JsonValue.self, from: JSONEncoder().encode(update)))
  }
  func lines() -> [String] {
    client.agentPanes["pane-agent"]?.messages.map(\.text) ?? []
  }
  // An engine that sends no line leaves the row to the transcript: no words of this client's.
  try apply(text: nil)
  #expect(lines() == [])

  try apply(text: line)
  #expect(lines() == [line])
  #expect(client.agentPanes["pane-agent"]?.messages.first?.role == .system)
  let read = TranscriptMessage(
    localId: "change-1", generation: 1, seq: "3", role: .system, kind: .system, text: line,
    complete: true)
  for replacing in [false, true] {
    client.agentPanes.update("pane-agent") {
      $0.mergeTranscriptPage(PaneTranscriptResult(items: [read]), replacing: replacing)
    }
    #expect(lines() == [line])
  }
}

@MainActor @Test func agentReplicaReplacesChunksTracksQuestionsAndResetsSnapshotState() throws {
  let client = EngineClient(socket: "/tmp/sn-agent-replica/engine.sock")
  let paneId = "pane-agent"
  showPane(client, paneId)
  func update(text: String, complete: Bool) throws {
    try client.applyAgentEvent(
      .paneUpdate,
      .encoded(
        PaneUpdateEvent.v0(
          AgentMessageUpdate(
            eventId: "1", at: "2026-09-11T00:00:00Z", paneId: paneId,
            kind: .agent_message_chunk, generation: 1, seq: "7", localId: "message-1",
            text: text, complete: complete))))
  }

  try update(text: "hel", complete: false)
  try update(text: "hello", complete: true)
  #expect(client.agentPanes[paneId]?.messages.count == 1)
  #expect(client.agentPanes[paneId]?.messages.first?.text == "hello")
  #expect(client.agentPanes[paneId]?.messages.first?.complete == true)

  let option = PermissionOption(optionId: "allow", kind: .allow_once, name: "Allow")
  try client.applyAgentEvent(
    .panePermissionRequested,
    .encoded(
      PanePermissionRequestedEvent(
        eventId: "2", at: "2026-09-11T00:00:01Z", paneId: paneId,
        requestId: "request-1", generation: 1, promptId: "prompt-1", title: "Run",
        detail: "Run the requested operation",
        presentation: PermissionPresentation(
          targetPath: "/project/note.txt", command: "ls -la\n",
          fileChanges: [PermissionFileChange(path: "/project/note.txt", newText: "hello\n")],
          previewOmitted: false), options: [option],
        expiresAt: "2026-09-11T00:30:01Z")))
  #expect(client.agentPanes[paneId]?.permission?.requestId == "request-1")
  #expect(client.agentPanes[paneId]?.permission?.presentation?.command == "ls -la\n")
  #expect(
    client.agentPanes[paneId]?.permission?.presentation?.fileChanges.first?.newText == "hello\n")

  try client.applyAgentEvent(
    .paneQueuePaused,
    .encoded(
      PaneQueueStateEvent(
        eventId: "3", at: "2026-09-11T00:00:02Z", paneId: paneId, paused: true,
        reason: "interrupted")))
  #expect(client.agentPanes[paneId]?.queuePaused == true)

  let authMethod = AuthMethod(id: "login", name: "Sign in", terminal: true)
  let session = AgentSession(
    harness: "agent", version: "1", fingerprint: "fingerprint", options: [],
    authMethods: [], queue: [], draft: false,
    role: .worker,
    harnessSwitch: AgentHarnessSwitch(fromHarness: "first", toHarness: "second"))
  let pane = Pane(
    paneId: paneId, workspaceId: "workspace", name: "Agent", cwd: "/tmp",
    mode: .agent, state: .idle, source: .protocol, confidence: 1, phrase: "Ready",
    generation: 1, cols: 80, rows: 24, record: true, agent: session)
  try client.applyAgentSnapshot([:], panes: [pane])
  #expect(client.agentPanes[paneId]?.permission == nil)
  #expect(client.agentPanes[paneId]?.queuePaused == false)
  #expect(client.agentPanes[paneId]?.authMethods.isEmpty == true)
  #expect(client.agentPanes[paneId]?.harnessSwitch?.phase == .switching)
  #expect(client.agentPanes[paneId]?.harnessSwitch?.fromHarness == "first")
  #expect(client.agentPanes[paneId]?.harnessSwitch?.toHarness == "second")

  try client.applyAgentEvent(
    .paneNeedsLogin,
    .encoded(
      PaneNeedsLoginEvent(
        eventId: "4", at: "2026-09-11T00:00:03Z", paneId: paneId,
        harness: "agent", authMethods: [authMethod])))
  #expect(client.agentPanes[paneId]?.authMethods.first?.id == "login")
  #expect(client.agentPanes[paneId]?.authMethods.first?.terminal == true)

  try client.applyAgentSnapshot([:], panes: [pane])
  #expect(client.agentPanes[paneId]?.authMethods.isEmpty == true)
}

@MainActor @Test func rejectedPermissionAppearsAsSystemMessageInPane() throws {
  let client = EngineClient(socket: "/tmp/sn-agent-replica/engine.sock")
  let paneId = "pane-agent"
  try client.applyAgentEvent(
    .paneUpdate,
    .encoded(
      PaneUpdateEvent.v0(
        AgentMessageUpdate(
          eventId: "1", at: "2026-09-25T00:00:00Z", paneId: paneId,
          kind: .system_message, generation: 1, seq: "1", localId: "blocked-request",
          text:
            "Soyeht blocked this permission request: no command to display. Nothing was approved.",
          complete: true))))
  let message = try #require(client.agentPanes[paneId]?.messages.first)
  #expect(message.role == .system)
  #expect(message.kind == .system)
  #expect(message.text.contains("Nothing was approved"))
}

@Test func remoteFailuresHideWireMethodAndKindFromPeople() {
  let failure = ClientFailure.remote(
    "pane_busy", "This pane is not waiting for sign-in")
  #expect(failure.localizedDescription == "This pane is not waiting for sign-in")
}

@MainActor @Test func agentTranscriptPagingUsesTheServerCursor() throws {
  let client = EngineClient(socket: "/tmp/sn-agent-paging/engine.sock")
  let paneId = "pane-agent"
  let newest = TranscriptMessage(
    localId: "message-100", generation: 1, seq: "100", role: .assistant, kind: .message,
    text: "Newest", complete: true)
  var view = AgentPaneView()
  view.mergeTranscriptPage(
    PaneTranscriptResult(items: [newest], nextCursor: "37"), replacing: true)
  client.agentPanes[paneId] = view

  #expect(client.agentPanes[paneId]?.hasOlderMessages == true)
  #expect(client.olderTranscriptParams(paneId)?.before == "37")
  #expect(client.olderTranscriptParams(paneId)?.before != newest.seq)

  let oldest = TranscriptMessage(
    localId: "message-1", generation: 1, seq: "1", role: .user, kind: .message,
    text: "Oldest", complete: true)
  view.mergeTranscriptPage(PaneTranscriptResult(items: [oldest]), replacing: false)
  #expect(view.messages.map(\.seq) == ["1", "100"])
  #expect(view.hasOlderMessages == false)
}

@MainActor @Test func harnessSwitchEventsStateTheRestartAndPreserveTheFailureFallback() throws {
  let client = EngineClient(socket: "/tmp/sn-agent-switch-events/engine.sock")
  let paneId = "pane-agent"
  try client.applyAgentEvent(
    .paneHarnessSwitchStarted,
    .encoded(
      PaneHarnessSwitchStartedEvent(
        eventId: "1", at: "2026-09-15T00:00:00Z", paneId: paneId,
        fromHarness: "first", toHarness: "second")))
  #expect(client.agentPanes[paneId]?.harnessSwitch?.phase == .switching)

  try client.applyAgentEvent(
    .paneHarnessSwitchDone,
    .encoded(
      PaneHarnessSwitchDoneEvent(
        eventId: "2", at: "2026-09-15T00:00:01Z", paneId: paneId,
        fromHarness: "first", toHarness: "second", newSessionId: "new-session",
        markerSeq: "9")))
  #expect(client.agentPanes[paneId]?.harnessSwitch?.phase == .restarted)
  #expect(client.agentPanes[paneId]?.harnessSwitch?.toHarness == "second")

  try client.applyAgentEvent(
    .paneHarnessSwitchFailed,
    .encoded(
      PaneHarnessSwitchFailedEvent(
        eventId: "3", at: "2026-09-15T00:00:02Z", paneId: paneId,
        fromHarness: "second", toHarness: "third", reason: "Candidate stopped",
        restored: true)))
  #expect(client.agentPanes[paneId]?.harnessSwitch?.phase == .failed)
  #expect(client.agentPanes[paneId]?.harnessSwitch?.reason == "Candidate stopped")
  #expect(client.agentPanes[paneId]?.harnessSwitch?.restored == true)
}

@MainActor @Test func pairedDeviceStartsAgentAuthenticationLikeTheMac() throws {
  let credential = DeviceCredential(
    engineId: "engine", deviceId: "device",
    address: try #require(URL(string: "ws://100.64.0.1:8291")),
    token: "token", key: Data(repeating: 0, count: 32), engineKey: Data(repeating: 1, count: 32))
  let client = EngineClient(credential: credential)

  #expect(client.pairedDevice)
  client.startAgentAuthentication("pane-agent", methodId: "login")

  // A paired device is a full remote control: no client-side refusal.
  #expect(client.problem != "Finish agent sign-in on the Mac.")
}

@Test func aDeadAgentPaneShowsTheReasonTheEngineGave() {
  let reason = "soyeht-mcp is not installed next to the engine"
  let notice = AgentPaneStatusPresentation.endedNotice(state: .dead, phrase: " \(reason)\n")
  #expect(notice?.text == reason)
  #expect(notice?.severity == .warning)
  #expect(AgentPaneStatusPresentation.endedNotice(state: .dead, phrase: "  ") == nil)
  for state in PaneState.allCases where state != .dead {
    #expect(AgentPaneStatusPresentation.endedNotice(state: state, phrase: reason) == nil)
  }
}

@MainActor @Test func agentSnapshotPrunesWebDraftsOfMissingPanesAndKeepsOpenOnes() throws {
  let client = EngineClient(socket: "/tmp/sn-agent-web-drafts/engine.sock")
  let draft = AgentWebAttachmentDraft(
    sourcePaneId: "web-1",
    package: WebElementPackage(url: "https://example.com", title: "Example", elements: []),
    images: [])
  client.agentWebDrafts["kept"] = draft
  client.agentWebDrafts["gone"] = draft
  let kept = Pane(
    paneId: "kept", workspaceId: "workspace", name: "Agent", cwd: "/tmp",
    mode: .agent, state: .idle, source: .protocol, confidence: 1, phrase: "Ready",
    generation: 1, cols: 80, rows: 24, record: true)

  try client.applyAgentSnapshot([:], panes: [kept])

  #expect(client.agentWebDrafts["gone"] == nil)
  #expect(client.agentWebDrafts["kept"]?.sourcePaneId == "web-1")
}

@MainActor @Test func customHarnessMutationsSucceedWhenFollowUpRefreshFails() async throws {
  let client = EngineClient(socket: "/tmp/sn-custom-harness-refresh/engine.sock")
  client.connected = true
  let launch = HarnessLaunch(
    id: "custom.demo", name: "Demo", command: "/bin/demo", args: [], version: "1")
  client.requestStub = { method, _ in
    switch method {
    case .harnessCustomCreate, .harnessCustomUpdate:
      return try .encoded(HarnessCustomMutationResult(harness: launch))
    case .harnessCustomRemove:
      return .object(["harnessId": .string(launch.id), "removed": .bool(true)])
    case .harnessCustomList, .harnessList:
      throw ClientFailure.requestTimeout(method.rawValue)
    default:
      throw ClientFailure.invalidFrame
    }
  }
  let created = try await client.createCustomHarness(launch)
  let updated = try await client.updateCustomHarness(launch)
  try await client.removeCustomHarness(launch.id)
  #expect(created.id == launch.id && updated.id == launch.id)
  #expect(client.problem == nil && client.quietFailures == 6)
}

@MainActor @Test func removingQueuedPromptRestoresDraftOnlyWhenEngineRemovedIt() async throws {
  let client = EngineClient(socket: "/tmp/sn-queue-remove/engine.sock")
  client.drafts = AgentPromptDrafts()
  let paneId = "pane-queue"
  client.upsertPane(PaneLayoutFixture.pane(paneId, workspace: "w", mode: .agent))
  var view = AgentPaneView()
  func queued(_ id: String, _ text: String) throws -> PromptItem {
    try JsonValue.object([
      "promptId": .string(id), "text": .string(text), "origin": .string("human"),
      "status": .string("queued"), "queuedAt": .string("2026-09-11T00:00:00Z"),
    ]).decoded(PromptItem.self)
  }
  view.queue = [try queued("pr-1", "already running"), try queued("pr-2", "still waiting")]
  client.agentPanes[paneId] = view
  var removed = false
  var done = false
  client.requestStub = { method, _ in
    guard method == .paneQueueRemove else { throw ClientFailure.invalidFrame }
    done = true
    return .object(["removed": .bool(removed)])
  }
  client.removeQueuedPrompt(paneId, promptId: "pr-1")
  try await waitUntil { done }

  removed = true
  done = false
  client.removeQueuedPrompt(paneId, promptId: "pr-2")
  try await waitUntil { client.drafts.text(for: paneId) == "still waiting" }
  #expect(client.problem == nil)
}

@MainActor @Test func presentedAgentHydrationStopsAfterReconnectWithoutClearingNewFlights()
  async throws
{
  let client = EngineClient(socket: "/tmp/sn-hydrate-reconnect/engine.sock")
  client.connected = true
  client.connectionRevision = 1
  let paneIds = ["pane-a", "pane-b", "pane-c"]
  for id in paneIds { client.upsertPane(PaneLayoutFixture.pane(id, workspace: "w", mode: .agent)) }
  let presented = paneIds.map { PresentedPane(paneId: $0, isVisible: true) }
  let gate = HeldGate()
  var requested: Set<String> = []
  client.requestStub = { _, params in
    let id = params["paneId"].string ?? ""
    requested.insert(id)
    if id == "pane-a" {
      await gate.wait()
      throw ClientFailure.disconnected
    }
    return try .encoded(PaneTranscriptResult(items: []))
  }
  let task = Task { await client.hydratePresentedAgentPanes(presented) }
  try await waitUntil { requested == ["pane-a"] }
  client.connected = false
  client.resetAgentSession()
  client.connected = true
  client.connectionRevision = 2
  client.agentTranscriptLoadsInFlight["pane-a"] = 2
  await gate.open()
  await task.value
  #expect(requested == ["pane-a"])
  #expect(client.agentTranscriptLoadsInFlight["pane-a"] == 2)
  #expect(client.quietFailures == 0)
}

@MainActor @Test func cancelledPresentedAgentHydrationStopsAndClearsInFlightPanes() async throws {
  let client = EngineClient(socket: "/tmp/sn-hydrate-cancel/engine.sock")
  client.connected = true
  client.connectionRevision = 1
  for id in ["pane-x", "pane-y"] {
    client.upsertPane(PaneLayoutFixture.pane(id, workspace: "w", mode: .agent))
  }
  var requested: Set<String> = []
  client.requestStub = { _, params in
    requested.insert(params["paneId"].string ?? "")
    try await Task.sleep(for: .seconds(1))
    return try .encoded(PaneTranscriptResult(items: []))
  }
  let presented = [
    PresentedPane(paneId: "pane-x", isVisible: true),
    PresentedPane(paneId: "pane-y", isVisible: true),
  ]
  let task = Task { await client.hydratePresentedAgentPanes(presented) }
  try await waitUntil { requested == ["pane-x"] }
  task.cancel()
  await task.value
  #expect(requested == ["pane-x"])
  #expect(client.agentTranscriptLoadsInFlight.isEmpty)
  #expect(client.quietFailures == 0)
}
