import Foundation
import SoyehtProtocol
import Testing
import UniformTypeIdentifiers

@testable import SoyehtClient

private let paneId = "pane-switch"
private let target = "registry.codex-acp"

private func agentPane(state: PaneState, agent: AgentSession) -> Pane {
  Pane(
    paneId: paneId, workspaceId: "workspace", name: "Claude", cwd: "/project", mode: .agent,
    state: state, source: .protocol, confidence: 1, phrase: "", generation: 1, cols: 80,
    rows: 24, record: true, agent: agent)
}

private func session(
  harness: String = "registry.claude-acp", canSignOut: Bool? = nil
) -> AgentSession {
  AgentSession(
    harness: harness, version: "1", fingerprint: "f", options: [], authMethods: [], queue: [],
    draft: false, role: .worker, canSignOut: canSignOut)
}

/// A client with one agent pane, as the engine leaves it while it switches.
@MainActor private func switchingClient(state: PaneState = .starting) -> EngineClient {
  let client = EngineClient(socket: "/tmp/sn-harness-switch-status/engine.sock")
  client.upsertPane(agentPane(state: state, agent: session()))
  client.agentPanes[paneId] = AgentPaneView()
  return client
}

@MainActor private func started(_ client: EngineClient) throws {
  try client.applyAgentEvent(
    .paneHarnessSwitchStarted,
    .encoded(
      PaneHarnessSwitchStartedEvent(
        eventId: "1", at: "2026-09-15T00:00:00Z", paneId: paneId,
        fromHarness: "registry.claude-acp", toHarness: target)))
}

@MainActor private func failed(_ client: EngineClient, restored: Bool, reason: String) throws {
  try client.applyAgentEvent(
    .paneHarnessSwitchFailed,
    .encoded(
      PaneHarnessSwitchFailedEvent(
        eventId: "2", at: "2026-09-15T00:00:01Z", paneId: paneId,
        fromHarness: "registry.claude-acp", toHarness: target, reason: reason,
        restored: restored)))
}

@MainActor @Test func aPaneSaysWhatTheVectorSaysAboutItsSwitch() throws {
  let cases = ContractVector.cases(try ContractVector.load("harness-switch"), "status")
  #expect(!cases.isEmpty)
  for item in cases {
    let name = item["name"].string ?? ""
    try ContractVector.expectKeys(
      item,
      ["name", "switch", "restored", "reason", "kind", "title", "detail", "takesMessages"], name)
    let phase = switchPhase(item["switch"].string)
    #expect(item["switch"] == .null || phase != nil, "\(name): an unknown switch phase")
    let view = phase.map {
      AgentHarnessSwitchView(
        fromHarness: "registry.claude-acp", toHarness: target, phase: $0,
        reason: item["reason"].string, restored: item["restored"].bool == true)
    }
    let status = HarnessSwitchModel.status(view, harnesses: [])
    #expect(status?.kind.rawValue == item["kind"].string, "\(name)")
    #expect(status?.title == item["title"].string, "\(name)")
    #expect(status?.detail == item["detail"].string, "\(name)")

    let takes = item["takesMessages"].bool == true
    let controls = AgentComposerControls(
      harnessName: "Codex", agent: nil, state: .idle, usage: nil, hasDraft: true,
      connected: true, switching: status)
    #expect(controls.action == .send(enabled: takes), "\(name)")
    #expect(controls.configurable == takes, "\(name)")
    #expect(controls.placeholder == (takes ? "Message Codex…" : status?.title), "\(name)")
  }
}

@MainActor @Test func aMessageTypedDuringASwitchStaysInTheComposer() throws {
  let client = switchingClient()
  client.connected = true
  try started(client)
  client.drafts.set("keep me", for: paneId)

  let sent = client.drafts.submit(paneId, to: client, expanding: { $0 })

  #expect(!sent)
  #expect(client.drafts.text(for: paneId) == "keep me")
  #expect(client.problem == nil)
  client.drafts.discard(paneId)
}

@MainActor @Test func aMessageTakenOutOfTheQueueReturnsWithItsFilesOnlyToAnEmptyComposer() throws {
  let client = switchingClient(state: .working)
  let drafts = client.drafts
  for name in ["first", "second", "gone"] {
    let file = try AgentAttachmentStaging.bytes(Data("hi".utf8), name: name, type: .plainText)
    drafts.keep(.init(files: [file], web: nil), with: name, in: paneId)
  }
  drafts.queueHolds(["first", "second"], in: paneId)
  #expect(drafts.sentFiles(with: "gone", in: paneId) == nil)

  drafts.set(" \n", for: paneId)
  for name in ["first", "second"] {
    let sent = drafts.sentFiles(with: name, in: paneId)
    drafts.takeBack(name, with: sent, for: paneId, client: client)
    #expect(drafts.text(for: paneId) == "first")
    let staged = drafts.attachments(for: paneId, linkHostFiles: false).items
    #expect(staged.map(\.name) == ["first"])
  }
  drafts.discard(paneId)
}

@Test func touchActionQueuesWhenADraftCanBeSentAndStopsOtherwise() {
  let agent = session()
  func touch(_ draft: Bool, on: Bool = true, preparing: Bool = false) -> AgentComposerAction {
    AgentComposerControls(
      harnessName: "Agent", agent: agent, state: .working, usage: nil, hasDraft: draft,
      connected: on, preparingAttachments: preparing
    ).touchAction
  }
  #expect(touch(false) == .stop(enabled: true))
  #expect(touch(true) == .send(enabled: true))
  #expect(touch(true, on: false) == .stop(enabled: false))
  #expect(touch(true, preparing: true) == .stop(enabled: true))
}

@MainActor @Test func aFailedSwitchStaysInThePaneUntilItIsRead() throws {
  let client = switchingClient()
  try started(client)
  #expect(client.harnessSwitchStatus(paneId)?.kind == .starting)
  #expect(client.harnessSwitchStatus(paneId)?.title == "Starting Codex…")
  // A switch that still runs cannot be dismissed.
  client.dismissHarnessSwitchFailure(paneId)
  #expect(client.harnessSwitchStatus(paneId)?.kind == .starting)

  try failed(client, restored: true, reason: "Not signed in.")

  #expect(
    client.harnessSwitchStatus(paneId)
      == HarnessSwitchStatus(
        kind: .failed, title: "The switch failed. The original agent is still running.",
        detail: "Not signed in."))
  client.dismissHarnessSwitchFailure(paneId)
  #expect(client.harnessSwitchStatus(paneId) == nil)
}

/// The pane already says why a switch that started has failed, so the request's own error is
/// not shown a second time; a request the engine refused started nothing and is shown.
@MainActor @Test func onlyARefusedSwitchIsLeftForTheCallerToShow() async {
  let codex = HarnessInfo(
    id: target, name: "Codex", available: true, capabilities: [], options: [], authMethods: [],
    source: .built_in, setupState: .ready)
  let failedAfterStart = await HarnessSwitchModel.run(target: codex) {
    throw ClientFailure.remote(
      ErrorKind.harness_switch_failed.rawValue, "The selected harness exited during startup")
  }
  let refused = await HarnessSwitchModel.run(target: codex) {
    throw ClientFailure.remote(ErrorKind.pane_busy.rawValue, "Another agent operation is pending")
  }

  #expect(failedAfterStart == .shownInPane)
  #expect(refused == .failed("Another agent operation is pending"))
}

private func readyHarness() -> HarnessInfo {
  HarnessInfo(
    id: target, name: "Second", available: true, capabilities: [], options: [], authMethods: [],
    source: .built_in, setupState: .ready)
}

@MainActor @Test func aSwitchErrorAfterStartShowsInPaneAndATranscriptReloadErrorDoesNotFailIt()
  async throws
{
  let targetHarness = readyHarness()

  // Case (a): RPC fails after pane.harness_switch_started arrived.
  let failing = switchingClient(state: .idle)
  failing.connected = true
  failing.requestStub = { method, _ in
    if method == .paneHarnessSwitch { try started(failing) }
    throw ClientFailure.remote(ErrorKind.internal_error.rawValue, "Switch interrupted.")
  }
  let failedOutcome = await failing.requestAgentHarnessSwitch(paneId, to: targetHarness)
  #expect(failedOutcome == .shownInPane)
  #expect(failing.agentPanes[paneId]?.harnessSwitch?.phase == .failed)
  #expect(failing.agentPanes[paneId]?.harnessSwitch?.reason == "Switch interrupted.")
  #expect(!HarnessSwitchModel.isSwitching(failing.agentPanes[paneId]?.harnessSwitch))

  // Case (b): switch completes, then the follow-up transcript reload throws.
  let reloading = switchingClient(state: .idle)
  reloading.connected = true
  reloading.requestStub = { method, _ in
    if method == .paneHarnessSwitch {
      return try .encoded(
        PaneHarnessSwitchResult(
          paneId: paneId, fromHarness: "first-harness", toHarness: target, newSessionId: "s2",
          markerSeq: "9"))
    }
    throw ClientFailure.remote(ErrorKind.not_found.rawValue, "Transcript unavailable.")
  }
  let doneOutcome = await reloading.requestAgentHarnessSwitch(paneId, to: targetHarness)
  #expect(doneOutcome == .switched(toHarness: target))
}

@MainActor @Test func aBusyRefusalKeepsTheRunningSwitchAndReportsTheReason() async throws {
  let client = switchingClient(state: .idle)
  client.connected = true
  try started(client)
  client.requestStub = { _, _ in
    throw ClientFailure.remote(ErrorKind.pane_busy.rawValue, "Another agent operation is pending")
  }

  let outcome = await client.requestAgentHarnessSwitch(paneId, to: readyHarness())

  #expect(outcome == .failed("Another agent operation is pending"))
  #expect(client.agentPanes[paneId]?.harnessSwitch?.phase == .switching)
  #expect(!client.canSwitchAgentHarness(paneId))
}

@MainActor @Test func anotherChangeOrALostConnectionLeavesTheCardOfTheChangeThatRuns() async throws
{
  let other = HarnessInfo(
    id: "registry.third", name: "Third", available: true, capabilities: [], options: [],
    authMethods: [], source: .built_in, setupState: .ready)
  for (requested, failure) in [
    (other, ClientFailure.remote(ErrorKind.internal_error.rawValue, "Did not start")),
    (readyHarness(), .disconnected),
  ] {
    let client = switchingClient(state: .idle)
    client.connected = true
    try started(client)
    client.requestStub = { _, _ in throw failure }

    let outcome = await client.requestAgentHarnessSwitch(paneId, to: requested)

    #expect(outcome == .failed(failure.localizedDescription))
    #expect(client.agentPanes[paneId]?.harnessSwitch?.phase == .switching)
  }
}

/// The done event says the new agent has the pane, not that it is idle: its first turn can
/// still run, and then a message queues by the rule of any running turn.
@MainActor @Test(arguments: [PaneState.idle, .working])
func theSwitchEndsWithTheDoneEventWhateverThePaneDoesNext(next: PaneState) throws {
  let client = switchingClient()
  try started(client)
  try client.applyAgentEvent(
    .paneHarnessSwitchDone,
    .encoded(
      PaneHarnessSwitchDoneEvent(
        eventId: "2", at: "2026-09-15T00:00:01Z", paneId: paneId,
        fromHarness: "registry.claude-acp", toHarness: target, newSessionId: "s2",
        markerSeq: "9")))

  let status = client.harnessSwitchStatus(paneId)
  #expect(status == nil)
  let controls = AgentComposerControls(
    harnessName: "Codex", agent: nil, state: next, usage: nil, hasDraft: true, connected: true,
    switching: status)
  let running = next == .working
  #expect(controls.action == (running ? .stop(enabled: true) : .send(enabled: true)))
  #expect(controls.queuesOnSubmit == running)
  #expect(controls.placeholder == (running ? "Queue a message for Codex…" : "Message Codex…"))
  #expect(controls.configurable)
}

/// A request to the engine that the test answers when it chooses.
@MainActor private final class Request {
  private(set) var asked = 0
  var answer: CheckedContinuation<HarnessSwitchOutcome, Never>?

  func ask() async -> HarnessSwitchOutcome {
    asked += 1
    return await withCheckedContinuation { answer = $0 }
  }
}

@MainActor @Test func aSecondPressWhileTheRequestIsOnItsWayAsksNothing() async {
  let codex = HarnessInfo(
    id: target, name: "Codex", available: true, capabilities: [], options: [], authMethods: [],
    source: .built_in, setupState: .ready)
  let submission = HarnessSwitchSubmission()
  let request = Request()
  let first = Task { @MainActor in await submission.submit(codex) { await request.ask() } }
  #expect(await settle { request.answer != nil })
  #expect(submission.requested == target)

  let second = await submission.submit(codex) { .switched(toHarness: target) }

  #expect(second == nil)
  #expect(request.asked == 1)
  // A request the engine did not take leaves its reason with the picker.
  request.answer?.resume(returning: .failed("Another agent operation is pending"))
  _ = await first.value
  #expect(submission.requested == nil)
  #expect(submission.refusal == "Another agent operation is pending")
  submission.clearRefusal()
  #expect(submission.refusal == nil)
  // A switch that started and failed is the pane's to tell.
  await submission.submit(codex) { .shownInPane }
  #expect(submission.refusal == nil)
}

/// The rows of an open popover keep their places: it closes when an event would move them, and
/// stays for one that does not.
@MainActor @Test func aPopoverOutlivesOnlyEventsThatMoveNothing() throws {
  let client = switchingClient(state: .idle)
  let opened = client.harnessPopoverSubject(paneId)

  client.upsertPane(agentPane(state: .working, agent: session()))
  #expect(client.harnessPopoverSubject(paneId) == opened, "a turn moves no row")
  // A sign-in completes: the account section would appear under the confirm button.
  client.upsertPane(agentPane(state: .idle, agent: session(canSignOut: true)))
  #expect(client.harnessPopoverSubject(paneId) != opened)
  client.upsertPane(agentPane(state: .idle, agent: session(harness: target)))
  #expect(client.harnessPopoverSubject(paneId) != opened, "another agent")
  client.upsertPane(agentPane(state: .idle, agent: session()))
  try started(client)
  #expect(client.harnessPopoverSubject(paneId) != opened, "a switch starts")
  try failed(client, restored: true, reason: "Not signed in.")
  #expect(
    client.harnessPopoverSubject(paneId) != opened, "a switch that started and failed at once")
}

@Test func theSecondClickOfADoubleClickEndsNothing() throws {
  let cases = ContractVector.cases(try ContractVector.load("harness-switch"), "endingPress")
  #expect(!cases.isEmpty)
  for item in cases {
    let name = item["name"].string ?? ""
    try ContractVector.expectKeys(item, ["name", "clicks", "acts"], name)
    let clicks = try item["clicks"].decoded(Int.self)
    #expect(PopoverPress.mayEnd(clicks: clicks) == (item["acts"].bool == true), "\(name)")
  }
}

@MainActor @Test func signingOutIsAskedBeforeItIsSent() throws {
  let actions = try #require(
    AgentAccountActions(agent: session(canSignOut: true), paneState: .idle, connected: true))
  let signOut = try #require(actions.items.first { $0.action == .signOut })
  let client = switchingClient(state: .idle)

  let asked = client.chooseAccountItem(signOut, paneId: paneId)

  #expect(asked == signOut)
  #expect(signOut.question?.title == ClientPolicy.signOutQuestion)
  #expect(signOut.question?.detail == ClientPolicy.signOutDetail)
}

#if os(macOS)
  import AppKit
  import Observation
  import SwiftUI

  @MainActor private final class Flag {
    var value = true
  }

  /// A popover's chip as the question sees it: whether it is open and what waits to be asked.
  @MainActor @Observable private final class Chip {
    var open = false
    var asked: AgentAccountItem?
  }

  private struct ChipView: View {
    @Bindable var chip: Chip

    var body: some View {
      Color.clear.forgetsTheQuestion($chip.asked, whenOpened: chip.open)
    }
  }

  /// A question that was never shown does not stop the next one.
  @MainActor @Test func openingThePopoverForgetsTheQuestionBefore() async throws {
    let actions = try #require(
      AgentAccountActions(agent: session(canSignOut: true), paneState: .idle, connected: true))
    let signOut = try #require(actions.items.first { $0.action == .signOut })
    let chip = Chip()
    let (host, window) = offscreenHost(ChipView(chip: chip))
    defer { window.contentView = nil }
    host.layoutSubtreeIfNeeded()
    chip.asked = signOut
    try await Task.sleep(for: .milliseconds(50))
    #expect(chip.asked == signOut, "closed, it keeps what is asked")

    chip.open = true
    let forgot = await settle {
      host.layoutSubtreeIfNeeded()
      return chip.asked == nil
    }

    #expect(forgot)
  }

  /// A key press has no click count, and asking AppKit for one raises.
  @MainActor @Test func aPressFromTheKeyboardActsAndADoubleClicksSecondDoesNot() throws {
    func click(_ count: Int) throws -> NSEvent {
      try #require(
        NSEvent.mouseEvent(
          with: .leftMouseUp, location: .zero, modifierFlags: [], timestamp: 0,
          windowNumber: 0, context: nil, eventNumber: 0, clickCount: count, pressure: 0))
    }
    let key = try #require(
      NSEvent.keyEvent(
        with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: 0,
        context: nil, characters: " ", charactersIgnoringModifiers: " ", isARepeat: false,
        keyCode: 49))

    let (first, second) = (try click(1), try click(2))

    #expect(PopoverPress.mayEnd(first))
    #expect(!PopoverPress.mayEnd(second))
    #expect(PopoverPress.mayEnd(key))
    #expect(PopoverPress.mayEnd(nil))
  }

  @MainActor @Test func theSwitchPopoverClosesOnceTheEngineStartsTheSwitch() async throws {
    let client = switchingClient(state: .idle)
    let presented = Flag()
    let (host, window) = offscreenHost(
      Color.clear.closesWhenItsSubjectChanges(
        client: client, paneId: paneId,
        isPresented: Binding(get: { presented.value }, set: { presented.value = $0 })))
    defer { window.contentView = nil }
    host.layoutSubtreeIfNeeded()
    try await Task.sleep(for: .milliseconds(50))
    #expect(presented.value, "nothing was asked yet")

    try started(client)
    let closed = await settle {
      host.layoutSubtreeIfNeeded()
      return !presented.value
    }

    #expect(closed)
  }

  /// The status row is in the conversation: a card above the composer while the switch runs and
  /// after it fails, and nothing before.
  @MainActor @Test func theConversationDrawsTheSwitchAboveItsComposer() throws {
    PaneInteriorRendering.registerFonts()
    let palette = TerminalColorTheme.neoMilk.palette
    let style = AgentConversationStyle.pane(SoyehtThemeColorSet(palette: palette))
    func render(_ client: EngineClient) throws -> NSBitmapImageRep {
      try #require(
        PaneInteriorRendering.bitmap(
          AgentConversationView(client: client, paneId: paneId, style: style),
          size: CGSize(width: 520, height: 520)))
    }
    let idle = switchingClient(state: .idle)
    let quiet = try render(idle)

    let running = switchingClient(state: .idle)
    try started(running)
    let starting = try render(running)
    try failed(running, restored: true, reason: "Not signed in.")
    let after = try render(running)

    func share(_ hex: String, of image: NSBitmapImageRep) -> Double {
      PaneInteriorRendering.share(of: hex, in: PaneInteriorRendering.histogram(image))
    }
    #expect(
      share(palette.canvas, of: starting) > share(palette.canvas, of: quiet) + 0.03,
      "no card while the switch runs")
    #expect(
      share(palette.warning, of: after) > share(palette.warning, of: quiet),
      "no failure in the pane")
  }
#endif
