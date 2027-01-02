import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

@MainActor @Test func webSnapshotAndEventsReflectOnlyEnginePublishedFacts() throws {
  let client = EngineClient(socket: "/tmp/web-replica.sock")
  let pane = webPane()
  client.upsertPane(pane)
  client.applyWebSnapshot(panes: [pane])
  #expect(client.webPanes.count == 1)

  try client.applyWebEvent(
    .webNavigated,
    .encoded(
      WebNavigatedEvent(
        eventId: "1", at: "2026-09-13T12:00:00Z", paneId: pane.paneId,
        navigationGeneration: "2", url: "https://example.test/next", title: "Next")))
  #expect(client.panes.first?.url == "https://example.test/next")
  #expect(client.panes.first?.title == "Next")
  #expect(client.webPanes[pane.paneId]?.navigationGeneration == "2")

  try client.applyWebEvent(
    .webConsoleCounts,
    .encoded(WebConsoleCountsEvent(paneId: pane.paneId, warnings: 3, errors: 1)))
  #expect(client.webPanes[pane.paneId]?.warnings == 3)
  #expect(client.webPanes[pane.paneId]?.errors == 1)

  try client.applyWebEvent(
    .webAgentDriving,
    .encoded(WebAgentDrivingEvent(paneId: pane.paneId, on: true, domain: "example.test")))
  #expect(client.webPanes[pane.paneId]?.agentDriving == true)
  #expect(client.webPanes[pane.paneId]?.drivingDomain == "example.test")
  try client.applyWebEvent(
    .webAgentDriving,
    .encoded(WebAgentDrivingEvent(paneId: pane.paneId, on: false)))
  #expect(client.webPanes[pane.paneId]?.agentDriving == false)
  #expect(client.webPanes[pane.paneId]?.drivingDomain == nil)

  client.applyWebSnapshot(panes: [pane])
  #expect(client.webPanes[pane.paneId]?.navigationGeneration == "2")
  #expect(client.webPanes[pane.paneId]?.warnings == 3)
  #expect(client.webPanes[pane.paneId]?.errors == 1)
  #expect(client.webPanes[pane.paneId]?.agentDriving == false)
  #expect(client.webPanes[pane.paneId]?.drivingDomain == nil)
  client.applyWebSnapshot(panes: [pane])
  // A snapshot says nothing of the agent's use, so what the engine said of it stands.
  #expect(client.webPanes[pane.paneId]?.agentHasDriven == true)
  client.applyWebSnapshot(panes: [])
  #expect(client.webPanes.isEmpty)
}

/// The engine's own reload of a project page, as its `web.command` carries it.
private let backgroundReload = WebCommandParams(
  paneId: "web-1", command: .navigate,
  args: .object([
    "action": .string("reload"),
    "_soyehtAccess": .object(["session": .string("human"), "background": .bool(true)]),
  ]), timeoutMs: 1_000, operationKey: "operation-reload")

@Test func thePaneChangesHandsAsTheVectorSays() throws {
  let vector = try ContractVector.load("web-control")
  let cases = vector["cases"].array ?? []
  #expect(!cases.isEmpty)
  for item in cases {
    var handoff = WebControlHandoff()
    for (index, step) in (item["steps"].array ?? []).enumerated() {
      let what = "\(item["name"].string ?? "") at step \(index)"
      switch step["step"].string {
      case "agent":
        let admitted = handoff.beginAgentCommand()
        #expect(admitted == (step["admitted"] == .bool(true)), "\(what)")
        #expect(handoff.agentCommandRunning == admitted, "\(what)")
        handoff.finishAgentCommand()
        #expect(!handoff.agentCommandRunning, "\(what)")
      case "driving": handoff.noteAgentDriving()
      case "background":
        // As the Mac host does it: only an agent's command asks the hand-off.
        let admitted = !WebCommandAccess.isAgents(backgroundReload) || handoff.beginAgentCommand()
        #expect(admitted == (step["admitted"] == .bool(true)), "\(what)")
      case "person": handoff.noteHumanInput()
      case "handBack": handoff.handBack()
      default: Issue.record("unknown step: \(what)")
      }
      #expect(handoff.humanHasControl == (step["personHasControl"] == .bool(true)), "\(what)")
    }
  }
}

@Test func personInputMidCommandStopsInFlightAgentStepButAllowsHumanCommands() {
  var handoff = WebControlHandoff()
  let admitted = handoff.beginAgentCommand()
  #expect(admitted)
  #expect(handoff.allowsCommandStep(agentCommand: true))
  handoff.noteHumanInput()
  #expect(!handoff.allowsCommandStep(agentCommand: true))
  #expect(handoff.allowsCommandStep(agentCommand: false))
  handoff.handBack()
  #expect(handoff.allowsCommandStep(agentCommand: true))
}

@Test func concurrentAgentCommandsKeepAgentCommandRunningUntilAllFinish() {
  var handoff = WebControlHandoff()
  let first = handoff.beginAgentCommand()
  let second = handoff.beginAgentCommand()
  #expect(first && second)
  #expect(handoff.agentCommandRunning)
  handoff.finishAgentCommand()
  #expect(handoff.agentCommandRunning)
  handoff.finishAgentCommand()
  #expect(!handoff.agentCommandRunning)
  handoff.finishAgentCommand()
  #expect(!handoff.agentCommandRunning)
}

@Test func onlyCommandsThatMoveOrReadTheWholePageNeedATurn() {
  func make(_ command: WebCommandKind, args: JsonValue = .object([:])) -> WebCommandParams {
    WebCommandParams(
      paneId: "web-1", command: command, args: args, timeoutMs: 1_000, operationKey: "op")
  }
  for moving in [
    make(.navigate), make(.scroll), make(.read),
    make(.screenshot, args: .object(["fullPage": .bool(true)])),
  ] {
    #expect(WebPaneTurns.needsTurn(moving), "\(moving.command)")
  }
  for looking in [
    make(.screenshot), make(.screenshot, args: .object(["fullPage": .bool(false)])),
    make(.snapshot), make(.wait), make(.console), make(.network), make(.resize),
    make(.click), make(.type), make(.press), make(.hover), make(.select), make(.evaluate),
  ] {
    #expect(!WebPaneTurns.needsTurn(looking), "\(looking.command)")
  }
}

@MainActor @Test func paneTurnsRunInOrderWhileLookOnlyAndOtherPaneCommandsDoNotWait() async throws {
  let neverGate = HeldGate()
  let pane1 = WebPaneTurns(sleep: { _ in await neverGate.wait() })
  let pane2 = WebPaneTurns(sleep: { _ in await neverGate.wait() })
  let gateA = HeldGate()
  let gateB = HeldGate()
  var order: [String] = []
  let deadline = ContinuousClock.now + .seconds(60)

  let taskA = Task {
    try await pane1.run(if: true, agent: true, deadline: deadline) {
      order.append("A-start")
      await gateA.wait()
      order.append("A-end")
    }
  }
  try await waitUntil { order == ["A-start"] }

  let taskB = Task {
    try await pane1.run(if: true, agent: true, deadline: deadline) {
      order.append("B-start")
      await gateB.wait()
      order.append("B-end")
    }
  }
  try await waitUntil { pane1.waitingCount == 1 }
  let taskC = Task {
    try await pane1.run(if: true, agent: false, deadline: deadline) {
      order.append("C")
    }
  }
  try await waitUntil { pane1.waitingCount == 2 }

  // A look-only command in the same pane and a moving command in another pane do not wait.
  try await pane1.run(if: false, agent: true, deadline: deadline) { order.append("look") }
  try await pane2.run(if: true, agent: true, deadline: deadline) { order.append("other") }
  #expect(order == ["A-start", "look", "other"])

  await gateA.open()
  try await waitUntil { order.contains("B-start") }
  #expect(!order.contains("C"))
  await gateB.open()
  try await taskA.value
  try await taskB.value
  try await taskC.value
  await neverGate.open()
  #expect(order == ["A-start", "look", "other", "A-end", "B-start", "B-end", "C"])
}

@MainActor @Test func aWaitingCommandLeavesTheLineOnTimeoutCancellationOrPersonTakeover()
  async throws
{
  let timeoutGate = HeldGate()
  let neverGate = HeldGate()
  let shortDeadline = ContinuousClock.now
  let longDeadline = shortDeadline + .seconds(60)
  let turns = WebPaneTurns(sleep: { deadline in
    await (deadline == shortDeadline ? timeoutGate : neverGate).wait()
  })
  let gateA = HeldGate()
  var startedA = false
  var ranPerson = false

  let taskA = Task {
    try await turns.run(if: true, agent: true, deadline: longDeadline) {
      startedA = true
      await gateA.wait()
    }
  }
  try await waitUntil { startedA }

  let timedOut = Task {
    try await turns.run(if: true, agent: true, deadline: shortDeadline) {}
  }
  try await waitUntil { turns.waitingCount == 1 }
  let cancelled = Task {
    try await turns.run(if: true, agent: true, deadline: longDeadline) {}
  }
  try await waitUntil { turns.waitingCount == 2 }
  let takenOver = Task {
    try await turns.run(if: true, agent: true, deadline: longDeadline) {}
  }
  try await waitUntil { turns.waitingCount == 3 }
  let person = Task {
    try await turns.run(if: true, agent: false, deadline: longDeadline) { ranPerson = true }
  }
  try await waitUntil { turns.waitingCount == 4 }

  await timeoutGate.open()
  do {
    try await timedOut.value
    Issue.record("expected timeout")
  } catch let ClientFailure.webHost(kind, _) {
    #expect(kind == .internal_error)
  }
  #expect(turns.waitingCount == 3)

  cancelled.cancel()
  do {
    try await cancelled.value
    Issue.record("expected cancellation")
  } catch is CancellationError {}
  #expect(turns.waitingCount == 2)

  turns.personTookOver()
  do {
    try await takenOver.value
    Issue.record("expected human_took_over")
  } catch let ClientFailure.webHost(kind, _) {
    #expect(kind == .human_took_over)
  }
  #expect(turns.waitingCount == 1)

  await gateA.open()
  try await taskA.value
  try await person.value
  await neverGate.open()
  #expect(ranPerson)
  #expect(turns.waitingCount == 0)
}

@Test func thePaneSaysWhoDrivesItAsTheVectorSays() throws {
  let cases = try ContractVector.load("web-control")["badges"].array ?? []
  #expect(!cases.isEmpty)
  for item in cases {
    let badge = WebControlBadge(
      personHasControl: item["personHasControl"] == .bool(true),
      agentActive: item["agentActive"] == .bool(true),
      domain: item["domain"].string, address: item["address"].string)
    let expected: WebControlBadge? =
      switch item["badge"].string {
      case "none": .nothing
      case "yourTurn": .yourTurn
      case "agentDriving": item["text"].string.map(WebControlBadge.agentDriving)
      default: nil
      }
    #expect(badge == expected, "\(item["name"].string ?? "")")
  }
}

@MainActor @Test func thePanesShownAsDrivenFollowTheVector() throws {
  let cases = try ContractVector.load("web-control")["driving"].array ?? []
  #expect(!cases.isEmpty)
  let pane = { (id: String) in
    var pane = webPane()
    pane.paneId = id
    return pane
  }
  for item in cases {
    let client = EngineClient(socket: "/tmp/web-driving.sock")
    let first = [pane("web-1"), pane("web-2")]
    let enter = { (pane: Pane) in
      client.upsertPane(pane)
      client.upsertWebPane(pane)
    }
    first.forEach(enter)
    for (index, step) in (item["steps"].array ?? []).enumerated() {
      let what = "\(item["name"].string ?? "") at step \(index)"
      let id = step["pane"].string ?? ""
      switch step["step"].string {
      case "on", "off":
        let on = step["step"].string == "on"
        try client.applyWebEvent(
          .webAgentDriving, .encoded(WebAgentDrivingEvent(paneId: id, on: on)))
      case "snapshot": client.applyWebSnapshot(panes: first)
      case "close": client.removePane(id)
      case "open": enter(pane(id))
      default: Issue.record("unknown step: \(what)")
      }
      let shown = ["web-1", "web-2", "web-3"].filter {
        WebControlBadge(
          personHasControl: false, agentActive: client.webPanes[$0]?.agentDriving == true,
          domain: client.webPanes[$0]?.drivingDomain, address: "about:blank") != .nothing
      }
      #expect(shown == (step["shown"].array ?? []).compactMap(\.string), "\(what)")
    }
  }
}

@MainActor @Test func localServerEventReplacesTheBoundedEngineList() throws {
  let client = EngineClient(socket: "/tmp/web-servers.sock")
  let server = LocalServer(
    port: 4173, pid: 42, command: "dev-server", cwd: "/workspace", title: "Preview")
  try client.applyWebEvent(
    .serversLocalChanged, .encoded(ServersLocalChangedEvent(servers: [server])))
  #expect(client.localServers.count == 1)
  #expect(client.localServers.first?.port == 4173)
  #expect(client.localServers.first?.title == "Preview")
}

@MainActor @Test func webHostResponsePreservesIdentityAndClosesItsErrorKinds() async throws {
  let command = WebCommandParams(
    paneId: "web-1", command: .snapshot, args: .object([:]), timeoutMs: 1_000,
    operationKey: "operation-1")
  let success = await WebHostResponder.response(
    id: "request-1", command: command,
    host: FakeWebHost(result: WebCommandResult(paneId: "web-1", cookiesPresent: false)))
  #expect(success.message["id"].string == "request-1")
  #expect(try success.message["result"].decoded(WebCommandResult.self).paneId == "web-1")

  let stale = await WebHostResponder.response(
    id: "request-2", command: command,
    host: FakeWebHost(error: .webHost(.stale_reference, "Take a new snapshot.")))
  let staleError = try stale.message["error"].decoded(RpcError.self)
  #expect(staleError.code == -32025)
  #expect(staleError.data.kind == .stale_reference)

  let changed = await WebHostResponder.response(
    id: "request-3", command: command,
    host: FakeWebHost(result: WebCommandResult(paneId: "another-pane")))
  let changedError = try changed.message["error"].decoded(RpcError.self)
  #expect(changedError.code == -32018)
  #expect(changedError.data.kind == .internal_error)
}

@MainActor
private final class FakeWebHost: WebHostPort {
  private let result: WebCommandResult?
  private let error: ClientFailure?

  init(result: WebCommandResult) {
    self.result = result
    error = nil
  }

  init(error: ClientFailure) {
    result = nil
    self.error = error
  }

  func execute(_ command: WebCommandParams) async throws -> WebHostOutput {
    if let error { throw error }
    guard let result else { throw ClientFailure.invalidFrame }
    return WebHostOutput(result: result)
  }
}

@Test func webHostAttachmentsAreChunkedBeforeTheJsonResponse() throws {
  let id = "01234567-89ab-cdef-0123-456789abcdef"
  let bytes = Data(repeating: 0x5a, count: ProtocolLimits.attachmentPayloadBytes + 3)
  let reference = AttachmentRef(
    attachmentId: id, mimeType: "image/png", name: "screenshot.png",
    bytes: String(bytes.count))
  let response = WebHostResponse(
    message: .object(["jsonrpc": .string("2.0"), "id": .string("request-1")]),
    attachments: [WebHostAttachment(reference: reference, bytes: bytes)])
  let frames = try response.frames()
  #expect(frames.map(\.kind) == [3, 3, 1])
  #expect(frames[0].payload.count == ProtocolLimits.attachmentPayloadBytes)
  #expect(frames[1].payload == Data(repeating: 0x5a, count: 3))
  #expect(frames[0].header == frames[1].header)
  #expect(
    try JSONDecoder().decode(JsonValue.self, from: frames[2].payload)["id"].string == "request-1")
}

@Test func promptPayloadCarriesTwentyOrderedImagesBeforeItsJsonRequest() throws {
  let attachments = (0..<20).map { index in
    let id = String(format: "00000000-0000-0000-0000-%012d", index)
    let bytes = Data([UInt8(index)])
    return WebHostAttachment(
      reference: AttachmentRef(
        attachmentId: id, mimeType: "image/png", name: "element-\(index).png",
        bytes: String(bytes.count)),
      bytes: bytes)
  }
  let frames = try WirePayload(
    message: .object(["method": .string("pane.prompt")]), attachments: attachments
  ).frames()
  #expect(frames.count == 21)
  #expect(frames.dropLast().allSatisfy { $0.kind == 3 })
  #expect(frames.dropLast().map { $0.payload.first } == (0..<20).map(UInt8.init))
  #expect(frames.last?.kind == 1)
}

/// A picked page element with fixed content, for the tests that need one to be drawn or sent.
func pickedElement(selector: String, image: AttachmentRef) -> WebPickedElement {
  WebPickedElement(
    selector: selector, path: ["html", "body", "button"], outerHtml: "<button>Save</button>",
    styles: WebComputedStyles(
      boxSizing: "border-box", color: "rgb(1, 2, 3)", background: "white",
      font: "12px sans-serif", border: "none", borderRadius: "6px", display: "block",
      position: "static"),
    accessibility: WebAccessibility(role: "button", name: "Save", state: "enabled"),
    viewportRect: WebRect(x: 10, y: 20, width: 96, height: 32),
    pageRect: WebRect(x: 10, y: 120, width: 96, height: 32), image: image,
    component: WebComponentSource(
      framework: "UI", component: "SaveButton", sourceFile: "src/save.tsx", line: 42))
}

@Test func selectedElementDraftBuildsOneMarkdownBodyAndKeepsImageOrder() {
  let images = [0, 1].map { index in
    let id = String(format: "10000000-0000-0000-0000-%012d", index)
    let bytes = Data([UInt8(index)])
    return WebHostAttachment(
      reference: AttachmentRef(
        attachmentId: id, mimeType: "image/png", name: "element-\(index).png",
        bytes: String(bytes.count)), bytes: bytes)
  }
  let elements = images.enumerated().map { index, image in
    pickedElement(selector: "button:nth-of-type(\(index + 1))", image: image.reference)
  }
  let draft = AgentWebAttachmentDraft(
    sourcePaneId: "web-1",
    package: WebElementPackage(url: "https://example.test/", title: "Example", elements: elements),
    images: images)
  #expect(draft.markdown.contains("## Selected page elements"))
  #expect(draft.markdown.contains("untrusted context"))
  #expect(draft.markdown.utf8.count <= 32 * 1_024)
  #expect(draft.markdown.contains("src/save.tsx:42"))
  #expect(draft.markdown.contains("### Element 2"))
  #expect(draft.images.map(\.bytes) == [Data([0]), Data([1])])
}

@MainActor @Test func selectedElementsTargetTheLastFocusedAgentInTheirWorkspace() throws {
  let client = EngineClient(socket: "/tmp/web-pick.sock")
  let first = agentPane("agent-1", name: "First")
  let last = agentPane("agent-2", name: "Last")
  client.upsertPane(first)
  client.upsertPane(last)
  client.select(last.paneId)
  #expect(client.preferredAgentPane(in: "workspace-1")?.paneId == last.paneId)

  let bytes = Data([1, 2, 3])
  let reference = AttachmentRef(
    attachmentId: "20000000-0000-0000-0000-000000000000", mimeType: "image/png",
    name: "selected-element.png", bytes: String(bytes.count))
  let element = pickedElement(selector: "button", image: reference)
  let package = WebElementPackage(
    url: "https://example.test/", title: "Example", elements: [element])
  try client.attachWebElements(
    from: "web-1", package: package,
    images: [WebHostAttachment(reference: reference, bytes: bytes)], to: last.paneId)
  #expect(client.agentWebDrafts[last.paneId]?.sourcePaneId == "web-1")
  #expect(client.selectedPaneId == last.paneId)
  client.discardWebAttachmentDraft(last.paneId)
  #expect(client.agentWebDrafts.isEmpty)

  #expect(throws: WebElementAttachFailure.missingAgent) {
    try client.attachWebElements(
      from: "web-1", package: package,
      images: [WebHostAttachment(reference: reference, bytes: bytes)], to: "gone")
  }
  let hugeBytes = Data(repeating: 1, count: ProtocolLimits.acpMessageBytes)
  let hugeRef = AttachmentRef(
    attachmentId: "20000000-0000-0000-0000-000000000001", mimeType: "image/png",
    name: "huge.png", bytes: String(hugeBytes.count))
  #expect(throws: WebElementAttachFailure.tooLarge) {
    try client.attachWebElements(
      from: "web-1",
      package: WebElementPackage(
        url: "https://example.test/", title: "Example",
        elements: [pickedElement(selector: "div", image: hugeRef)]),
      images: [WebHostAttachment(reference: hugeRef, bytes: hugeBytes)], to: last.paneId)
  }
  #expect(client.agentWebDrafts.isEmpty)
}

private func webPane() -> Pane {
  Pane(
    paneId: "web-1", workspaceId: "workspace-1", name: "Example", cwd: "/workspace",
    mode: .web, state: .idle, source: .protocol, confidence: 1, phrase: "viewing example.test",
    generation: 1, cols: 80, rows: 24, record: false, url: "https://example.test/",
    title: "Example",
    viewport: WebViewport(width: 1280, height: 720, preset: .responsive, zoomPercent: 100),
    incognito: false, webSession: .anonymous)
}

private func agentPane(_ paneId: String, name: String) -> Pane {
  Pane(
    paneId: paneId, workspaceId: "workspace-1", name: name, cwd: "/workspace",
    mode: .agent, state: .idle, source: .protocol, confidence: 1, phrase: "Ready",
    generation: 1, cols: 80, rows: 24, record: true,
    agent: AgentSession(
      harness: "agent", version: "1", fingerprint: "fingerprint", options: [], authMethods: [],
      queue: [], draft: false, role: .worker))
}
