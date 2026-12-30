import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

private func source(_ paneId: String = "s1", name: String = "Chief") -> AgentMessageSource {
  AgentMessageSource(paneId: paneId, name: name, harness: "harness")
}

private func message(
  _ id: String, from sender: AgentMessageSource = source(),
  state: TerminalMessageState = .queued, reason: AgentMessageReason? = .busy,
  preview: String = "Check the build"
) -> TerminalMessageItem {
  TerminalMessageItem(
    messageId: id, promptId: "pr-\(id)", source: sender, state: state, reason: reason,
    preview: preview, acceptedAt: "2026-12-28T00:00:00Z", attempts: 0)
}

private func terminalPane(
  _ id: String = "p", workspace: String = "w", state: PaneState = .idle,
  messages: [TerminalMessageItem]? = nil
) -> Pane {
  var pane = PaneLayoutFixture.pane(id, workspace: workspace, mode: .terminal)
  pane.state = state
  pane.terminalHarness = TerminalHarness(id: "harness", name: "Harness")
  pane.terminalMessages = messages
  return pane
}

@MainActor private func makeClient(
  panes: [Pane] = [], capability: Bool = true
) -> EngineClient {
  let client = EngineClient(socket: "/tmp/sn-terminal-messages/engine.sock")
  client.connected = true
  if capability { client.engineCapabilities = [EngineCapability.terminal_messages.rawValue] }
  client.upsertWorkspace(
    Workspace(workspaceId: "w", name: "Work", path: "/tmp", layout: .object([:])))
  client.panes = panes
  return client
}

private func eventEnvelope(_ method: EventName, params: JsonValue) -> JsonValue {
  .object(["jsonrpc": .string("2.0"), "method": .string(method.rawValue), "params": params])
}

@MainActor @Test func eventAddsChangesDropsPaneUpdateKeepsAndSnapshotReplaces() throws {
  let client = makeClient(panes: [terminalPane()])
  let first = message("m:1001", state: .queued, reason: .busy, preview: "First")
  try client.receive(
    message: eventEnvelope(
      .paneMessage, params: try .encoded(PaneMessageEvent(paneId: "p", message: first))))
  #expect(client.pane("p")?.terminalMessages?.map(\.messageId) == ["m:1001"])
  #expect(client.pane("p")?.terminalMessages?.map(\.state) == [.queued])

  let updated = message("m:1001", state: .typing, reason: nil, preview: "First")
  try client.receive(
    message: eventEnvelope(
      .paneMessage, params: try .encoded(PaneMessageEvent(paneId: "p", message: updated))))
  #expect(client.pane("p")?.terminalMessages?.map(\.messageId) == ["m:1001"])
  #expect(client.pane("p")?.terminalMessages?.map(\.state) == [.typing])

  // `pane.updated` omits `terminalMessages` and must not wipe the held list.
  var renamed = terminalPane()
  renamed.name = "Renamed"
  try client.receive(
    message: eventEnvelope(
      .paneUpdated, params: .object(["pane": try .encoded(renamed)])))
  #expect(client.pane("p")?.name == "Renamed")
  #expect(client.pane("p")?.terminalMessages?.map(\.messageId) == ["m:1001"])
  #expect(client.pane("p")?.terminalMessages?.map(\.state) == [.typing])

  // An ended state drops the item.
  let ended = message("m:1001", state: .delivered, reason: nil, preview: "First")
  try client.receive(
    message: eventEnvelope(
      .paneMessage, params: try .encoded(PaneMessageEvent(paneId: "p", message: ended))))
  #expect(client.pane("p")?.terminalMessages == nil)

  // Add one, then replace with a new snapshot.
  try client.receive(
    message: eventEnvelope(
      .paneMessage, params: try .encoded(PaneMessageEvent(paneId: "p", message: first))))
  let replacement = message("m:2002", state: .needs_you, reason: nil, preview: "From snap")
  let snapPane = terminalPane(messages: [replacement])
  let snapWorkspace = Workspace(workspaceId: "w", name: "Work", path: "/tmp", layout: .object([:]))
  try client.receive(
    message: eventEnvelope(
      .stateSnapshotPart,
      params: try .encoded(
        StateSnapshotPartEvent(
          snapshotId: "s1", index: 0, of: 2, section: .panes,
          data: .array([try .encoded(snapPane)])))))
  try client.receive(
    message: eventEnvelope(
      .stateSnapshotPart,
      params: try .encoded(
        StateSnapshotPartEvent(
          snapshotId: "s1", index: 1, of: 2, section: .workspaces,
          data: .array([try .encoded(snapWorkspace)])))))
  try client.applySnapshot(
    try .encoded(StateSnapshotResult(snapshotId: "s1", cursor: "10", parts: 2)))
  #expect(client.pane("p")?.terminalMessages?.map(\.messageId) == ["m:2002"])
  #expect(client.pane("p")?.terminalMessages?.map(\.state) == [.needs_you])
}

@MainActor @Test func choiceOfMessageWordsButtonsAndCapability() throws {
  let waiting = message("m:1", from: source("s1", name: "Alpha"), state: .queued, reason: .busy)
  let held = message("m:2", from: source("s2", name: "Beta"), state: .queued, reason: .by_hand)
  let stuck = message("m:3", from: source("s1", name: "Alpha"), state: .needs_you, reason: nil)

  // Priority: needs_you > held > first.
  #expect(TerminalMessagesPolicy.shown(in: [waiting, held, stuck])?.messageId == "m:3")
  #expect(TerminalMessagesPolicy.shown(in: [waiting, held])?.messageId == "m:2")
  #expect(TerminalMessagesPolicy.shown(in: [waiting])?.messageId == "m:1")

  // Strip with multiple messages from the same sender offers Dismiss all and +N more.
  let pane = terminalPane(messages: [waiting, held, stuck])
  let withoutCap = makeClient(panes: [pane], capability: false)
  #expect(withoutCap.terminalMessageStrip(for: pane) == nil)
  let withCap = makeClient(panes: [pane], capability: true)
  let strip = try #require(withCap.terminalMessageStrip(for: pane))
  #expect(strip.messageId == "m:3")
  #expect(strip.headline == "Alpha: Check the build")
  #expect(strip.moreText == "+2 more")
  #expect(strip.reasonText == "It may still be in the input line. Check it there.")
  #expect(!strip.canPaste && strip.canDismiss)
  #expect(strip.dismissAllTitle == "Dismiss all from Alpha")

  // Reason text and buttons for every state and reason.
  let cases: [(TerminalMessageState, AgentMessageReason?, String, Bool, Bool)] = [
    (.queued, .busy, "Waits for the turn to end", true, true),
    (.queued, .turn_end, "Waits for the turn to end", true, true),
    (.queued, .draft, "Waits: the input line holds a draft", true, true),
    (.queued, .question, "Waits for your answer to the question", true, true),
    (.queued, .starting, "Waits for the program to start", true, true),
    (.queued, .behind, "Waits behind another message", true, true),
    (.queued, .not_running, "Waits for the program to run again", false, true),
    (.queued, .by_hand, "Soyeht cannot type it here. Paste it, then press Enter.", true, true),
    (.queued, .unverified, "Soyeht cannot type it here. Paste it, then press Enter.", true, true),
    (.queued, .no_paste, "Soyeht cannot type it here. Paste it, then press Enter.", true, true),
    (.queued, nil, "Waits", true, true),
    (.pasted, nil, "Pasted. Press Enter in the terminal to send it.", false, true),
    (.needs_you, nil, "It may still be in the input line. Check it there.", false, true),
  ]
  for (state, reason, words, paste, dismiss) in cases {
    let item = message("m:c", state: state, reason: reason)
    let one = try #require(TerminalMessagesPolicy.strip(for: terminalPane(messages: [item])))
    #expect(one.reasonText == words, "\(state) \(String(describing: reason))")
    #expect(one.canPaste == paste, "paste \(state) \(String(describing: reason))")
    #expect(one.canDismiss == dismiss, "dismiss \(state) \(String(describing: reason))")
    #expect(one.moreText == nil && one.dismissAllTitle == nil)
  }
}

@MainActor @Test func needsYouCountsHeldAndNeedsYouMessagesButNotWaitingOnes() {
  let waiting = terminalPane("t1", messages: [message("m:1", state: .queued, reason: .busy)])
  let held = terminalPane("t2", messages: [message("m:2", state: .queued, reason: .by_hand)])
  let stuck = terminalPane("t3", messages: [message("m:3", state: .needs_you, reason: nil)])
  let client = makeClient(panes: [waiting, held, stuck])
  #expect(client.needsYouCount == 2)
  let needs = NeedsYouPolicy.shown(client.needsYouRows(), filter: .needsYou, query: "")
  #expect(needs.map(\.paneId) == ["t2", "t3"])
  #expect(needs.first?.summary == "Chief: Check the build")
}

@MainActor @Test func refusedPasteStaysOnScreenAndSuccessfulPasteSelectsPane() async throws {
  let item = message("m:1001", state: .queued, reason: .by_hand, preview: "Run tests")
  let client = makeClient(panes: [terminalPane(messages: [item])])
  var finish: CheckedContinuation<Void, Never>?
  client.requestStub = { method, _ in
    #expect(method == .paneMessagePaste)
    await withCheckedContinuation { finish = $0 }
    throw ClientFailure.remote(ErrorKind.harness_busy.rawValue, "A question is open")
  }

  #expect(client.pasteTerminalMessage(paneId: "p", messageId: "m:1001"))
  let busyPane = try #require(client.pane("p"))
  #expect(client.terminalMessageStrip(for: busyPane)?.busy == true)
  #expect(!client.pasteTerminalMessage(paneId: "p", messageId: "m:1001"))
  await settle { finish != nil }
  finish?.resume()
  await settle { client.pane("p").flatMap { client.terminalMessageStrip(for: $0)?.busy } == false }

  let failedPane = try #require(client.pane("p"))
  let failed = try #require(client.terminalMessageStrip(for: failedPane))
  #expect(failed.messageId == "m:1001", "message stays after refusal")
  #expect(failed.failure?.contains("A question is open") == true)

  // Successful paste clears failure, updates state, and selects the pane.
  client.requestStub = { method, _ in
    if method == .paneMessagePaste {
      return try .encoded(
        PaneMessagePasteResult(
          messageId: "m:1001", state: .pasted, acceptedBytes: 9, complete: true))
    }
    return .object([:])
  }
  #expect(client.pasteTerminalMessage(paneId: "p", messageId: "m:1001"))
  await settle { client.pane("p")?.terminalMessages?.first?.state == .pasted }
  let pastedPane = try #require(client.pane("p"))
  let pasted = try #require(client.terminalMessageStrip(for: pastedPane))
  #expect(pasted.failure == nil && !pasted.canPaste && pasted.canDismiss)
  #expect(client.selectedPaneId == "p")

  // Dismiss removes the message.
  client.requestStub = { method, _ in
    // Selecting the pane after the paste asks for its stream and focus too.
    guard method == .paneMessageDismiss else { return .object([:]) }
    return try .encoded(PaneMessageDismissResult(messageIds: ["m:1001"]))
  }
  #expect(client.dismissTerminalMessage(paneId: "p", messageId: "m:1001"))
  await settle { client.pane("p")?.terminalMessages == nil }
  let emptyPane = try #require(client.pane("p"))
  #expect(client.terminalMessageStrip(for: emptyPane) == nil)
}

@MainActor @Test func typingAndTypedMessagesGetNoStripAndDoNotCountInMore() throws {
  let typing = message("m:1", state: .typing, reason: nil)
  let typed = message("m:2", state: .typed, reason: nil)
  let waiting = message("m:3", state: .queued, reason: .busy)
  let held = message("m:4", state: .queued, reason: .by_hand)

  #expect(TerminalMessagesPolicy.strip(for: terminalPane(messages: [typing])) == nil)
  #expect(TerminalMessagesPolicy.strip(for: terminalPane(messages: [typed])) == nil)
  #expect(TerminalMessagesPolicy.strip(for: terminalPane(messages: [typing, typed])) == nil)

  let one = try #require(
    TerminalMessagesPolicy.strip(for: terminalPane(messages: [typing, waiting])))
  #expect(one.messageId == "m:3" && one.moreText == nil)

  let two = try #require(
    TerminalMessagesPolicy.strip(for: terminalPane(messages: [typing, typed, waiting, held])))
  #expect(two.messageId == "m:4" && two.moreText == "+1 more")
}

@MainActor @Test func lateCallAnswerDoesNotTouchNewerCallOrRemovedState() async throws {
  let item = message("m:1", state: .queued, reason: .by_hand, preview: "Run tests")
  let client = makeClient(panes: [terminalPane(messages: [item])])
  var continuations: [CheckedContinuation<Void, Never>] = []
  client.requestStub = { _, _ in
    let index = continuations.count
    await withCheckedContinuation { continuations.append($0) }
    if index == 0 {
      throw ClientFailure.remote(ErrorKind.harness_busy.rawValue, "Stale refusal")
    }
    return try .encoded(
      PaneMessagePasteResult(messageId: "m:1", state: .pasted, acceptedBytes: 9, complete: true))
  }

  #expect(client.pasteTerminalMessage(paneId: "p", messageId: "m:1"))
  await settle { continuations.count == 1 }
  client.disconnect()
  client.connected = true
  client.engineCapabilities = [EngineCapability.terminal_messages.rawValue]
  // The first call goes on over the reconnection, and the strip says so.
  #expect(!client.pasteTerminalMessage(paneId: "p", messageId: "m:1"))
  client.terminalMessageCalls.removeValue(forKey: "p")
  #expect(client.pasteTerminalMessage(paneId: "p", messageId: "m:1"))
  await settle { continuations.count == 2 }

  // First call ends late with an error: must leave the second call busy with no failure.
  continuations[0].resume()
  try await Task.sleep(for: .milliseconds(20))
  let during = try #require(client.pane("p").flatMap { client.terminalMessageStrip(for: $0) })
  #expect(during.busy && during.failure == nil)

  continuations[1].resume()
  await settle { client.pane("p")?.terminalMessages?.first?.state == .pasted }
  #expect(client.terminalMessageCalls["p"] == nil)

  // A call whose state was removed must not put the pane back into the dictionary.
  client.panes = [terminalPane(messages: [message("m:2", state: .queued, reason: .by_hand)])]
  var removedFinish: CheckedContinuation<Void, Never>?
  client.requestStub = { _, _ in
    await withCheckedContinuation { removedFinish = $0 }
    throw ClientFailure.remote(ErrorKind.harness_busy.rawValue, "Late failure")
  }
  #expect(client.pasteTerminalMessage(paneId: "p", messageId: "m:2"))
  await settle { removedFinish != nil }
  client.terminalMessageCalls.removeValue(forKey: "p")
  removedFinish?.resume()
  try await Task.sleep(for: .milliseconds(20))
  #expect(client.terminalMessageCalls["p"] == nil)
}

@MainActor @Test func aFailureIsShownOnlyOnTheMessageItIsAbout() async throws {
  let first = message("m:1", state: .queued, reason: .by_hand)
  let second = message("m:2", state: .queued, reason: .by_hand)
  let client = makeClient(panes: [terminalPane(messages: [first, second])])
  client.requestStub = { _, _ in
    throw ClientFailure.remote(ErrorKind.harness_busy.rawValue, "A question is open")
  }
  func strip() -> TerminalMessageStrip? {
    client.pane("p").flatMap { client.terminalMessageStrip(for: $0) }
  }
  #expect(client.pasteTerminalMessage(paneId: "p", messageId: "m:1"))
  await settle { strip()?.failure != nil }
  #expect(strip()?.messageId == "m:1" && strip()?.failure != nil)

  // The strip stays while the engine is out of reach.
  client.disconnect()
  #expect(strip()?.messageId == "m:1")

  client.panes = [terminalPane(messages: [second])]
  #expect(strip()?.messageId == "m:2" && strip()?.failure == nil)
}

@MainActor @Test func latePasteDoesNotJumpBackAfterMovingPaneOrWorkspace() async throws {
  let first = terminalPane("p1", workspace: "w1", messages: [message("m:1", reason: .by_hand)])
  let other = terminalPane("p2", workspace: "w1")
  let client = makeClient(panes: [first, other])
  client.upsertWorkspace(
    Workspace(workspaceId: "w1", name: "One", path: "/tmp/1", layout: .object([:])))
  client.upsertWorkspace(
    Workspace(workspaceId: "w2", name: "Two", path: "/tmp/2", layout: .object([:])))
  client.select("p1")

  // Moving to another pane while paste is in flight keeps selection on the new pane.
  var finish: CheckedContinuation<Void, Never>?
  client.requestStub = { method, _ in
    guard method == .paneMessagePaste else { return .object([:]) }
    await withCheckedContinuation { finish = $0 }
    return try .encoded(
      PaneMessagePasteResult(messageId: "m:1", state: .pasted, acceptedBytes: 5, complete: true))
  }
  #expect(client.pasteTerminalMessage(paneId: "p1", messageId: "m:1"))
  await settle { finish != nil }
  client.select("p2")
  finish?.resume()
  await settle { client.pane("p1")?.terminalMessages?.first?.state == .pasted }
  #expect(client.selectedPaneId == "p2")
  #expect(client.shownWorkspaceId == "w1")

  // Moving to an empty workspace while paste is in flight does not jump back to w1.
  let third = terminalPane("p3", workspace: "w1", messages: [message("m:2", reason: .by_hand)])
  client.panes = [first, other, third]
  client.select("p3")
  finish = nil
  client.requestStub = { method, _ in
    guard method == .paneMessagePaste else { return .object([:]) }
    await withCheckedContinuation { finish = $0 }
    return try .encoded(
      PaneMessagePasteResult(messageId: "m:2", state: .pasted, acceptedBytes: 5, complete: true))
  }
  #expect(client.pasteTerminalMessage(paneId: "p3", messageId: "m:2"))
  await settle { finish != nil }
  client.selectWorkspace("w2")
  finish?.resume()
  await settle { client.pane("p3")?.terminalMessages?.first?.state == .pasted }
  #expect(client.shownWorkspaceId == "w2")
}

@MainActor @Test func runOnceBlocksSameKeyUntilDoneAndAllowsOtherKeys() async {
  let client = makeClient()
  var firstDone: CheckedContinuation<Void, Never>?
  var secondDone: CheckedContinuation<Void, Never>?
  var runs = 0

  #expect(
    client.runOnce("split:p1") {
      runs += 1
      await withCheckedContinuation { firstDone = $0 }
    })
  #expect(client.actionsInFlight.contains("split:p1"))
  #expect(!client.runOnce("split:p1") { runs += 1 })
  #expect(
    client.runOnce("split:p2") {
      runs += 1
      await withCheckedContinuation { secondDone = $0 }
    })
  await settle { firstDone != nil && secondDone != nil }
  #expect(runs == 2)
  #expect(client.actionsInFlight == ["split:p1", "split:p2"])

  firstDone?.resume()
  await settle { !client.actionsInFlight.contains("split:p1") }
  #expect(client.actionsInFlight == ["split:p2"])
  #expect(client.runOnce("split:p1") { runs += 1 })
  await settle { runs == 3 && !client.actionsInFlight.contains("split:p1") }

  secondDone?.resume()
  await settle { client.actionsInFlight.isEmpty }
}
