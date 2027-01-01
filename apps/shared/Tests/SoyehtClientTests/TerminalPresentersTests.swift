import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// The engine's side of a paired device's terminal streams, as the presenters see it.
@MainActor private final class FakeControl: TerminalStreamControl {
  var isConnected = true
  var terminals: Set<String> = ["a", "b"]
  var streams: Set<String> = []
  var alone: Set<String> = []
  var log: [String] = []

  func isTerminal(_ paneId: String) -> Bool { terminals.contains(paneId) }
  func hasStream(_ paneId: String) -> Bool { streams.contains(paneId) }
  func isShownAlone(_ paneId: String) -> Bool { alone.contains(paneId) }
  func subscribeStream(_ paneId: String) async throws {
    log.append("subscribe \(paneId)")
    streams.insert(paneId)
  }
  func unsubscribeStream(_ paneId: String) async throws { log.append("unsubscribe \(paneId)") }
  func dropStream(_ paneId: String) {
    log.append("drop \(paneId)")
    streams.remove(paneId)
  }
  func run(_ action: @escaping @MainActor () async throws -> Void) {
    Task { try? await action() }
  }
}

/// Lets the requests the presenters started finish.
@MainActor private func settle() async {
  for _ in 0..<30 { await Task.yield() }
}

@MainActor private func presenters(
  _ control: FakeControl, _ body: (TerminalPresenters) async throws -> Void
) async rethrows {
  try await body(TerminalPresenters(control: control))
}

@MainActor @Test func aViewMountedWhileConnectedAsksForItsPanesScreen() async {
  let control = FakeControl()
  await presenters(control) { presenters in
    presenters.attach(NSObject(), paneId: "a")
    await settle()
    #expect(control.log == ["subscribe a"])
    #expect(presenters.isPresented("a"))
    #expect(!presenters.isPresented("b"))
  }
}

@MainActor @Test func aViewMountedWithoutAConnectionAsksNothingAndTheConnectionAsksForIt()
  async throws
{
  let control = FakeControl()
  control.isConnected = false
  try await presenters(control) { presenters in
    let first = NSObject()
    let second = NSObject()
    presenters.attach(first, paneId: "a")
    presenters.attach(second, paneId: "b")
    await settle()
    #expect(control.log.isEmpty)

    // The reconnect: the snapshot is in, the views were never rebuilt, no stream exists.
    control.isConnected = true
    try await presenters.resubscribe()
    #expect(control.log == ["subscribe a", "subscribe b"])

    // A pane that already has its stream is not asked twice.
    try await presenters.resubscribe()
    #expect(control.log.count == 2)
  }
}

@MainActor @Test func aViewReplacedBeforeTheOldOneGoesKeepsTheStreamAndGetsTheScreen() async {
  let control = FakeControl()
  await presenters(control) { presenters in
    let old = NSObject()
    let replacement = NSObject()
    presenters.attach(old, paneId: "a")
    await settle()

    // A card rebuilt (rotation, side by side to tab group): its stream exists, its view is new.
    presenters.attach(replacement, paneId: "a")
    await settle()
    #expect(control.log == ["subscribe a", "subscribe a"])

    presenters.detach(old, paneId: "a")
    await settle()
    #expect(control.log == ["subscribe a", "subscribe a"])
    #expect(control.streams == ["a"])
    #expect(presenters.isPresented("a"))

    presenters.detach(replacement, paneId: "a")
    await settle()
    #expect(control.log.suffix(2) == ["drop a", "unsubscribe a"])
    #expect(!presenters.isPresented("a"))
  }
}

@MainActor @Test func theLastViewOfAPaneEndsItsStreamAndNoOtherPane() async {
  let control = FakeControl()
  await presenters(control) { presenters in
    let views = ["a": NSObject(), "b": NSObject()]
    for (paneId, view) in views { presenters.attach(view, paneId: paneId) }
    await settle()

    presenters.detach(views["a"] ?? NSObject(), paneId: "a")
    await settle()

    #expect(control.log.suffix(2) == ["drop a", "unsubscribe a"])
    #expect(control.streams == ["b"])
    #expect(presenters.isPresented("b"))
  }
}

@MainActor @Test func aSinglePaneScreenThatTookThePaneOverKeepsItsStream() async {
  let control = FakeControl()
  await presenters(control) { presenters in
    let board = NSObject()
    presenters.attach(board, paneId: "a")
    await settle()

    // The board dropped to one pane; the single-pane screen subscribed for the same pane.
    control.alone = ["a"]
    presenters.detach(board, paneId: "a")
    await settle()

    #expect(control.log == ["subscribe a"])
    #expect(control.streams == ["a"])
  }
}

@MainActor @Test func aViewThatWasNeverRegisteredEndsNothing() async {
  let control = FakeControl()
  // Both objects stay alive to the end: a freed one would give its identity to the next.
  let registered = NSObject()
  let stranger = NSObject()
  defer { withExtendedLifetime((registered, stranger)) {} }
  await presenters(control) { presenters in
    presenters.attach(registered, paneId: "a")
    await settle()

    presenters.detach(stranger, paneId: "a")
    await settle()

    #expect(control.log == ["subscribe a"])
    #expect(presenters.isPresented("a"))
  }
}

// MARK: The client

/// The requests a client sent to the engine.
@MainActor private final class Requests {
  var log: [String] = []
}

extension Requests {
  /// Makes `client` answer every request with `answer`, and records what it was asked.
  @MainActor static func recording(
    _ client: EngineClient, answer: JsonValue = .object([:])
  ) -> Requests {
    let requests = Requests()
    client.requestStub = { method, params in
      requests.log.append("\(method.rawValue) \(params["paneId"].string ?? "")")
      return answer
    }
    return requests
  }
}

/// A connected client holding terminal panes `a`, `b` and `c`, whose engine answers every request.
@MainActor private func client(selected: String? = nil) throws -> (EngineClient, Requests) {
  let client = EngineClient(socket: "/tmp/terminal-presenters.sock")
  // A busy machine takes longer than the real limit between two steps of a test.
  client.replayGate = TerminalReplayGate(timeout: .seconds(600))
  for (index, id) in ["a", "b", "c"].enumerated() {
    try client.applyPaneCreated(
      PaneCreatedEvent(
        eventId: String(index + 1), at: "2026-10-20T12:00:00Z",
        pane: PaneLayoutFixture.pane(id, workspace: "work", mode: .terminal)))
  }
  client.select(selected)
  client.connected = true
  return (client, Requests.recording(client))
}

@MainActor func installStream(_ client: EngineClient, _ paneId: String) throws {
  try client.terminalStreams.install(
    paneId: paneId,
    info: StreamInfo(
      streamId: "stream-\(paneId)", paneId: paneId, generation: 1, firstRetainedOffset: "0",
      nextOffset: "0", binaryPaneRef: paneId.unicodeScalars.first?.value ?? 1))
}

@MainActor @Test func theSelectionLeavingAPaneKeepsTheStreamWhileAViewShowsIt() async throws {
  let (client, requests) = try client(selected: "a")
  try installStream(client, "a")
  try installStream(client, "b")
  client.terminalPresenters.attach(NSObject(), paneId: "a")
  await settle()
  requests.log.removeAll()

  try await client.unsubscribeAfterSelecting(from: "a")
  try await client.unsubscribeAfterSelecting(from: "b")

  // `a` is on screen in a board; `b` is not, so it ends as before.
  #expect(requests.log == ["pane.stream.unsubscribe b"])
  #expect(client.terminalStreams.contains("a"))
  #expect(!client.terminalStreams.contains("b"))
}

@MainActor @Test func aReconnectAsksForEveryTerminalAViewShowsAndTheSelectedOne() async throws {
  let (client, requests) = try client(selected: "c")
  client.connected = false
  let boardViews = [NSObject(), NSObject()]
  defer { withExtendedLifetime(boardViews) {} }
  client.terminalPresenters.attach(boardViews[0], paneId: "a")
  client.terminalPresenters.attach(boardViews[1], paneId: "b")
  await settle()
  #expect(requests.log.isEmpty)

  // The step a session ends with, as a paired device takes it: the app came back, the snapshot
  // is in, and the board's views never mounted again.
  try await client.settleConnection(followsEveryTerminal: false)

  #expect(client.connected)
  #expect(
    requests.log
      == ["pane.stream.subscribe c", "pane.stream.subscribe a", "pane.stream.subscribe b"])
}

/// Workspace `w1` holds the terminals `a` and `b` and the agent `g`; `w2` holds the terminals `c` and
/// `d`. A surface exists for `a`, `c` and `d`; `g` is selected.
@MainActor private func macWithSurfaces() throws -> (EngineClient, Requests) {
  let client = EngineClient(socket: "/tmp/terminal-presenters.sock")
  let layout =
    [("a", "w1", PaneMode.terminal), ("b", "w1", .terminal), ("g", "w1", .agent)]
    + [("c", "w2", .terminal), ("d", "w2", .terminal)]
  for (index, (id, workspace, mode)) in layout.enumerated() {
    try client.applyPaneCreated(
      PaneCreatedEvent(
        eventId: String(index + 1), at: "2026-11-18T12:00:00Z",
        pane: PaneLayoutFixture.pane(id, workspace: workspace, mode: mode)))
  }
  client.select("g")
  for id in ["a", "c", "d"] { client.claimTerminalOutput(paneId: id, owner: client) { _, _ in } }
  return (client, Requests.recording(client, answer: .object(["items": .array([])])))
}

@MainActor @Test func theMacLoadsTheSelectedPaneThenSubscribesTheScreenAndThenTheOtherSurfaces()
  async throws
{
  let (client, requests) = try macWithSurfaces()

  try await client.settleConnection(followsEveryTerminal: true)

  // `b` has no surface: it asks for its screen when one appears.
  #expect(
    requests.log
      == [
        "pane.queue.list g", "pane.transcript g", "pane.stream.subscribe a",
        "pane.stream.subscribe c", "pane.stream.subscribe d",
      ])
}

@MainActor @Test func aSurfaceThatAppearsAfterItsOutputWentNowhereAsksForTheScreenAgain()
  async throws
{
  let (client, requests) = try client(selected: "b")
  try installStream(client, "a")
  // The stream's replay arrived before any surface claimed the pane.
  client.deliverTerminalOutput(to: "a", bytes: Data("history".utf8), reset: false)
  client.claimTerminalOutput(paneId: "a", owner: client) { _, _ in }

  client.refreshTerminal("a")
  await settle()

  #expect(requests.log == ["pane.stream.subscribe a"])
}

@MainActor @Test func aSurfaceThatTookTheReplayDoesNotAskForItAgain() async throws {
  let (client, requests) = try client(selected: "b")
  try installStream(client, "a")
  client.claimTerminalOutput(paneId: "a", owner: client) { _, _ in }
  client.deliverTerminalOutput(to: "a", bytes: Data("history".utf8), reset: false)

  client.refreshTerminal("a")
  await settle()

  #expect(requests.log.isEmpty)
}

@MainActor @Test func aBoardTerminalGoingAwayFreesItsSinkAndStream() async throws {
  let (client, requests) = try client(selected: "b")
  let view = NSObject()
  client.claimTerminalOutput(paneId: "a", owner: view) { _, _ in }
  client.attachBoardTerminal(paneId: "a", owner: view)
  try installStream(client, "a")
  await settle()
  requests.log.removeAll()
  #expect(client.terminalOutputSinkCount == 1)

  client.detachBoardTerminal(paneId: "a", owner: view)
  await settle()

  #expect(client.terminalOutputSinkCount == 0)
  #expect(!client.terminalStreams.contains("a"))
  #expect(requests.log == ["pane.stream.unsubscribe a"])
}

@MainActor @Test func aReplacedBoardTerminalLeavesTheNewViewsSinkAndStream() async throws {
  let (client, requests) = try client(selected: "b")
  var delivered: [String] = []
  let old = NSObject()
  let replacement = NSObject()
  client.claimTerminalOutput(paneId: "a", owner: old) { _, _ in delivered.append("old") }
  client.attachBoardTerminal(paneId: "a", owner: old)
  client.claimTerminalOutput(paneId: "a", owner: replacement) { _, _ in delivered.append("new") }
  client.attachBoardTerminal(paneId: "a", owner: replacement)
  try installStream(client, "a")
  await settle()
  requests.log.removeAll()

  client.detachBoardTerminal(paneId: "a", owner: old)
  await settle()
  client.deliverTerminalOutput(to: "a", bytes: Data("x".utf8), reset: false)

  #expect(requests.log.isEmpty)
  #expect(delivered == ["new"])
  #expect(client.terminalStreams.contains("a"))
}

@MainActor @Test func theBoardGivingWayToTheSinglePaneScreenDoesNotEndItsStream() async throws {
  let (client, requests) = try client(selected: "a")
  let boardView = NSObject()
  client.claimTerminalOutput(paneId: "a", owner: boardView) { _, _ in }
  client.attachBoardTerminal(paneId: "a", owner: boardView)
  await settle()

  // The single-pane screen follows the selection on the one sink and subscribes by itself.
  client.claimTerminalOutput(owner: NSObject()) { _, _ in }
  try installStream(client, "a")
  requests.log.removeAll()
  client.detachBoardTerminal(paneId: "a", owner: boardView)
  await settle()

  #expect(requests.log.isEmpty)
  #expect(client.terminalStreams.contains("a"))
}

@MainActor @Test(arguments: [true, false])
func aConnectionToAnEngineWithNoPaneSettlesAndAsksForNothing(everyTerminal: Bool) async throws {
  let client = EngineClient(socket: "/tmp/terminal-presenters.sock")
  let requests = Requests.recording(client)

  try await client.settleConnection(followsEveryTerminal: everyTerminal)

  #expect(client.connected)
  #expect(requests.log.isEmpty)
}

@MainActor @Test func aMacWhoseSelectedPaneIsNotATerminalSettlesWithoutAnyScreen() async throws {
  let client = EngineClient(socket: "/tmp/terminal-presenters.sock")
  try client.applyPaneCreated(
    PaneCreatedEvent(
      eventId: "1", at: "2026-11-19T12:00:00Z",
      pane: PaneLayoutFixture.pane("g", workspace: "w", mode: .agent)))
  client.select("g")
  let requests = Requests.recording(client, answer: .object(["items": .array([])]))

  try await client.settleConnection(followsEveryTerminal: true)

  #expect(requests.log == ["pane.queue.list g", "pane.transcript g"])
}

@MainActor @Test func aMacWhoseSelectedTerminalHasNoSurfaceYetSubscribesTheOthersOnly() async throws
{
  let (client, requests) = try client(selected: "b")
  client.claimTerminalOutput(paneId: "a", owner: client) { _, _ in }

  try await client.settleConnection(followsEveryTerminal: true)

  // `b` is selected and asks for its screen when its surface appears.
  #expect(requests.log == ["pane.stream.subscribe a"])
}

@MainActor @Test func aClientThatReadsTheSelectedTerminalThroughTheSelectionSinkSubscribesIt()
  async throws
{
  let (client, requests) = try client(selected: "b")
  client.terminalOutput = { _, _ in }

  try await client.settleConnection(followsEveryTerminal: true)

  // A paired device has no surface per pane, only the screen that follows its selection.
  #expect(requests.log == ["pane.stream.subscribe b"])
}

/// A client with the terminals `a`, `b` and `c`, a surface each, which answers subscribes through
/// `answer` and says what it was asked.
@MainActor private func macWithThreeSurfaces(
  _ answer: @escaping @MainActor (EngineClient, String) throws -> JsonValue
) throws -> (EngineClient, Requests) {
  let (client, requests) = try client(selected: "a")
  for id in ["a", "b", "c"] { client.claimTerminalOutput(paneId: id, owner: client) { _, _ in } }
  client.requestStub = { [unowned client] method, params in
    let paneId = params["paneId"].string ?? ""
    requests.log.append("\(method.rawValue) \(paneId)")
    return try answer(client, paneId)
  }
  return (client, requests)
}

@MainActor @Test func aTerminalTheEngineRefusesDoesNotEndTheSession() async throws {
  let (client, requests) = try macWithThreeSurfaces { _, paneId in
    if paneId == "b" { throw ClientFailure.remote("not_found", "Pane not found") }
    return .object([:])
  }

  try await client.settleConnection(followsEveryTerminal: true)

  #expect(client.connected)
  #expect(requests.log.map { $0.split(separator: " ").last! } == ["a", "b", "c"])
}

@MainActor @Test func aTerminalThatClosedWhileItWaitedForItsTurnIsNotAskedFor() async throws {
  let (client, requests) = try macWithThreeSurfaces { client, paneId in
    // The person closes `b` while the first subscribe is being answered.
    if paneId == "a" { client.discardTerminalPane("b") }
    if paneId == "a" { client.panes.removeAll { $0.paneId == "b" } }
    return .object([:])
  }

  try await client.settleConnection(followsEveryTerminal: true)

  #expect(requests.log == ["pane.stream.subscribe a", "pane.stream.subscribe c"])
}

@MainActor @Test func aTerminalSubscribedWhileTheConnectionSettlesIsNotReplayedAgain() async throws
{
  let (client, requests) = try macWithThreeSurfaces { client, paneId in
    // The person clicks `c` while the first subscribe is being answered: its stream arrives.
    if paneId == "a" { try installStream(client, "c") }
    return .object([:])
  }

  try await client.settleConnection(followsEveryTerminal: true)

  #expect(requests.log == ["pane.stream.subscribe a", "pane.stream.subscribe b"])
}

@MainActor @Test func aTerminalReturnedToWhileItsStreamEndsGetsAnotherAfterIt() async throws {
  let (client, requests) = try client(selected: "a")
  try installStream(client, "a")
  let gate = HeldGate()
  client.requestStub = { method, params in
    requests.log.append("\(method.rawValue) \(params["paneId"].string ?? "")")
    if method == .paneStreamUnsubscribe { await gate.wait() }
    return .object([:])
  }
  client.select("b")
  let leaving = Task { try await client.unsubscribeAfterSelecting(from: "a") }
  try await waitUntil { requests.log.contains("pane.stream.unsubscribe a") }

  client.select("a")
  try await waitUntil { requests.log.contains("pane.stream.subscribe a") }
  await gate.open()
  try await leaving.value

  #expect(
    requests.log.filter { $0.hasPrefix("pane.stream") && $0.hasSuffix(" a") }
      == ["pane.stream.unsubscribe a", "pane.stream.subscribe a"])
}

/// Subscribes `paneId` by installing its stream and delivering `output`, optionally ending the
/// replay at once or holding the first subscribe request on `holdFirst`.
@MainActor private func stubTerminalSubscribe(
  _ client: EngineClient, output: String, endsReplay: Bool = true, holdFirst: HeldGate? = nil
) -> Requests {
  let requests = Requests()
  var gate = holdFirst
  client.requestStub = { [unowned client] method, params in
    let paneId = params["paneId"].string ?? ""
    requests.log.append("\(method.rawValue) \(paneId)")
    if method == .paneStreamSubscribe {
      if let held = gate {
        gate = nil
        await held.wait()
      }
      try installStream(client, paneId)
      client.deliverTerminalOutput(to: paneId, bytes: Data(output.utf8), reset: false)
      if endsReplay { client.replayGate.replayEnded(paneId) }
    }
    return .object([:])
  }
  return requests
}

@MainActor private func captureScreen(of client: EngineClient) -> @MainActor () -> String {
  var screen = Data()
  client.terminalOutput = { bytes, reset in
    if reset { screen.removeAll() }
    screen.append(bytes)
  }
  return { String(decoding: screen, as: UTF8.self) }
}

@MainActor @Test func aTerminalWhoseOutputWasDroppedIsAskedForAgainWhenSelected() async throws {
  let (client, _) = try client(selected: nil)
  let requests = stubTerminalSubscribe(client, output: "SWIFT_READY> ")
  let screen = captureScreen(of: client)

  // Output arrives while nothing is selected: nobody takes it.
  try await client.subscribe("a")
  #expect(screen().isEmpty)

  client.select("a")
  try await waitUntil { screen().contains("SWIFT_READY>") }
  #expect(requests.log.filter { $0 == "pane.stream.subscribe a" }.count == 2)
}

@MainActor @Test func aQuestionDuringAFlightReplaysOnlyWhenOutputWasDropped() async throws {
  let (client, _) = try client(selected: nil)
  let requests = stubTerminalSubscribe(client, output: "PROMPT> ", endsReplay: false)
  let screen = captureScreen(of: client)

  // First flight drops output and waits for `stream.replay_done`; selection arrives mid-flight.
  let dropped = Task { try await client.subscribe("a") }
  try await waitUntil { requests.log == ["pane.stream.subscribe a"] && !client.replayGate.isIdle }
  client.select("a")
  try await waitUntil { client.terminalSubscriptionsInFlight["a"] == true }
  client.replayGate.replayEnded("a")
  try await waitUntil { screen().contains("PROMPT>") }
  client.replayGate.replayEnded("a")
  try await dropped.value
  #expect(requests.log.filter { $0 == "pane.stream.subscribe a" }.count == 2)

  // Nothing dropped during a flight: a second question while in flight causes no second replay.
  requests.log.removeAll()
  let kept = Task { try await client.subscribe("a") }
  try await waitUntil { requests.log == ["pane.stream.subscribe a"] && !client.replayGate.isIdle }
  client.refreshTerminal()
  try await waitUntil { client.terminalSubscriptionsInFlight["a"] == true }
  client.replayGate.replayEnded("a")
  try await kept.value
  #expect(requests.log == ["pane.stream.subscribe a"])
}

@MainActor @Test func aBackgroundTerminalWhoseOutputWasDroppedIsNotAskedForAgain() async throws {
  let (client, _) = try client(selected: nil)
  let requests = stubTerminalSubscribe(client, output: "bg")

  // Nobody looks at `a`, `b`, or `c`: output is dropped, and none is asked for again.
  for id in ["a", "b", "c"] { try await client.subscribe(id) }
  await settle()

  #expect(
    requests.log
      == ["pane.stream.subscribe a", "pane.stream.subscribe b", "pane.stream.subscribe c"])
  #expect(client.terminalsWithDroppedOutput == ["a", "b", "c"])
}

@MainActor @Test func aCancelledSessionDoesNothingOnTheNewConnection() async throws {
  let (client, _) = try client(selected: "a")
  for id in ["a", "b"] { client.claimTerminalOutput(paneId: id, owner: client) { _, _ in } }
  let requests = stubTerminalSubscribe(client, output: "hi", endsReplay: false)

  let old = Task { try await client.settleConnection(followsEveryTerminal: true) }
  try await waitUntil { requests.log == ["pane.stream.subscribe a"] && !client.replayGate.isIdle }

  // `stop()` cancels the old session and disconnects; a new connection is up right away.
  old.cancel()
  client.disconnect()
  client.connected = true
  client.connectionRevision &+= 1
  client.terminalSubscriptionsInFlight["a"] = false

  await #expect(throws: CancellationError.self) { try await old.value }
  #expect(requests.log == ["pane.stream.subscribe a"])
  #expect(client.terminalSubscriptionsInFlight["a"] == false)
}

/// `ask` comes while the text of "a" is being read: the whole of it is asked for once more.
@MainActor private func expectAnotherReplay(
  of client: EngineClient, _ requests: Requests, after ask: () -> Void
) async throws {
  let flight = Task { try await client.subscribe("a") }
  try await waitUntil { requests.log == ["pane.stream.subscribe a"] && !client.replayGate.isIdle }
  ask()
  try await waitUntil { client.terminalSubscriptionsInFlight["a"] == true }
  client.replayGate.replayEnded("a")
  try await waitUntil { requests.log.count == 2 || client.replayGate.isIdle }
  #expect(requests.log.count == 2)
  client.replayGate.replayEnded("a")
  try await flight.value
}

@MainActor @Test func aNewViewClaimingAnEmptySlotDuringAFlightGetsAWholeReplay() async throws {
  let (client, _) = try client(selected: "a")
  let requests = stubTerminalSubscribe(client, output: "PROMPT> ", endsReplay: false)
  let (old, replacement, board) = (NSObject(), NSObject(), NSObject())
  defer { withExtendedLifetime((old, replacement, board)) {} }
  var (selectedOut, boardOut) = (Data(), Data())
  client.claimTerminalOutput(owner: old) { _, _ in }
  try await expectAnotherReplay(of: client, requests) {
    client.releaseTerminalOutput(owner: old)
    client.claimTerminalOutput(owner: replacement) { bytes, _ in selectedOut.append(bytes) }
    client.refreshTerminal()
  }
  #expect(String(decoding: selectedOut, as: UTF8.self) == "PROMPT> ")

  requests.log.removeAll()
  try await expectAnotherReplay(of: client, requests) {
    client.claimTerminalOutput(paneId: "a", owner: board) { bytes, _ in boardOut.append(bytes) }
    client.attachBoardTerminal(paneId: "a", owner: board)
  }
  #expect(String(decoding: boardOut, as: UTF8.self) == "PROMPT> ")
}

@MainActor @Test func leavingATerminalWaitingOnTheReplayGateDoesNotResubscribeIt() async throws {
  let (client, requests) = try client(selected: "a")
  client.requestStub = { [unowned client] method, params in
    let paneId = params["paneId"].string ?? ""
    requests.log.append("\(method.rawValue) \(paneId)")
    if method == .paneStreamSubscribe {
      try installStream(client, paneId)
      if paneId != "a" { client.replayGate.replayEnded(paneId) }
    }
    return .object([:])
  }
  let first = Task { try await client.subscribe("a") }
  try await waitUntil { requests.log == ["pane.stream.subscribe a"] && !client.replayGate.isIdle }

  let queued = Task { try await client.subscribe("b") }
  let board = NSObject()
  defer { withExtendedLifetime(board) {} }
  client.claimTerminalOutput(paneId: "c", owner: board) { _, _ in }
  client.attachBoardTerminal(paneId: "c", owner: board)
  try await waitUntil {
    client.terminalSubscriptionsInFlight["b"] == false
      && client.terminalSubscriptionsInFlight["c"] == false
  }

  try await client.unsubscribeAfterSelecting(from: "b")
  client.detachBoardTerminal(paneId: "c", owner: board)
  try await waitUntil { requests.log.contains("pane.stream.unsubscribe c") }

  client.replayGate.replayEnded("a")
  try await first.value
  try await queued.value
  await settle()

  #expect(
    requests.log
      == [
        "pane.stream.subscribe a", "pane.stream.unsubscribe b", "pane.stream.unsubscribe c",
      ])
  #expect(!client.terminalStreams.contains("b") && !client.terminalStreams.contains("c"))
  #expect(client.replayGate.isIdle)
}

@MainActor @Test func aTerminalRebuiltDuringAFlightGetsAWholeReplay() async throws {
  let (client, _) = try client(selected: "a")
  let requests = stubTerminalSubscribe(client, output: "PROMPT> ", endsReplay: false)
  let old = NSObject()
  let replacement = NSObject()
  var rebuiltOutput = Data()
  client.claimTerminalOutput(paneId: "a", owner: old) { _, _ in }
  try await expectAnotherReplay(of: client, requests) {
    client.claimTerminalOutput(paneId: "a", owner: replacement) { bytes, _ in
      rebuiltOutput.append(bytes)
    }
    client.attachBoardTerminal(paneId: "a", owner: replacement)
  }
  #expect(String(decoding: rebuiltOutput, as: UTF8.self) == "PROMPT> ")
}

@MainActor @Test func aRedrawWhileAReplayIsReadAsksForAnother() async throws {
  let (client, _) = try client(selected: "a")
  let requests = stubTerminalSubscribe(client, output: "PROMPT> ", endsReplay: false)
  let view = NSObject()
  client.claimTerminalOutput(paneId: "a", owner: view) { _, _ in }
  try await expectAnotherReplay(of: client, requests) { client.redrawTerminal("a") }
}

@MainActor @Test func aRedrawAsksForTheTextOnceTheProgramHasTheNewSize() async throws {
  let (client, _) = try client(selected: "a")
  let requests = stubTerminalSubscribe(client, output: "PROMPT> ")
  client.resize(paneId: "a", cols: 80, rows: 24)
  client.redrawTerminal("a")
  try await waitUntil { requests.log.count == 2 }
  #expect(requests.log == ["pane.resize a", "pane.stream.subscribe a"])
}

/// A first subscribe of "a" whose request is on its way until the gate opens.
@MainActor private func subscribeHeld(
  _ client: EngineClient
) async throws -> (Task<Void, any Error>, HeldGate, Requests) {
  let held = HeldGate()
  let requests = stubTerminalSubscribe(
    client, output: "PROMPT> ", endsReplay: false, holdFirst: held)
  let first = Task { try await client.subscribe("a") }
  try await waitUntil { requests.log == ["pane.stream.subscribe a"] }
  return (first, held, requests)
}

@MainActor @Test func leavingAndReenteringDuringSubscribeKeepsTheGateAndNewFlight() async throws {
  let (client, _) = try client(selected: "a")
  let old = NSObject()
  let replacement = NSObject()
  defer { withExtendedLifetime((old, replacement)) {} }
  client.claimTerminalOutput(paneId: "a", owner: old) { _, _ in }
  let (first, firstSubscribe, requests) = try await subscribeHeld(client)

  try await client.unsubscribeAfterSelecting(from: "a")
  #expect(client.terminalSubscriptionsInFlight["a"] == nil)

  let second = Task { try await client.subscribe("a") }
  try await waitUntil { client.terminalSubscriptionsInFlight["a"] == false }

  await firstSubscribe.open()
  await settle()
  // The first replay has not ended yet, so the second subscribe waits for its turn.
  #expect(requests.log.filter { $0 == "pane.stream.subscribe a" }.count == 1)

  client.replayGate.replayEnded("a")
  try await first.value
  try await waitUntil { requests.log.filter { $0 == "pane.stream.subscribe a" }.count == 2 }
  #expect(client.terminalSubscriptionsInFlight["a"] == false)

  client.claimTerminalOutput(paneId: "a", owner: replacement) { _, _ in }
  #expect(client.terminalsWithDroppedOutput.contains("a"))
  client.refreshTerminal()
  try await waitUntil { client.terminalSubscriptionsInFlight["a"] == true }
  #expect(requests.log.filter { $0 == "pane.stream.subscribe a" }.count == 2)

  client.replayGate.replayEnded("a")
  try await waitUntil { requests.log.filter { $0 == "pane.stream.subscribe a" }.count == 3 }
  client.replayGate.replayEnded("a")
  try await second.value
  #expect(client.terminalSubscriptionsInFlight["a"] == nil)
  #expect(client.replayGate.isIdle)
}

@MainActor @Test func discardingATerminalCancelsAnActiveWaitWithoutPoisoningTheNextReplay()
  async throws
{
  let (client, _) = try client(selected: "a")
  let (first, firstSubscribe, requests) = try await subscribeHeld(client)
  // Discarding before `awaitReplayEnd` does not poison `ended`.
  client.discardTerminalPane("a")
  await firstSubscribe.open()
  await settle()
  #expect(!client.replayGate.isIdle)

  // Discarding while waiting in `awaitReplayEnd` stops the wait immediately.
  client.discardTerminalPane("a")
  try await first.value
  #expect(client.replayGate.isIdle)
}
