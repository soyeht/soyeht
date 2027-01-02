import Foundation
import SoyehtProtocol

/// What the presenters need from the client to keep a terminal's stream alive: the engine's
/// subscribe and unsubscribe requests, and the replica and sink that follow them.
@MainActor protocol TerminalStreamControl: AnyObject {
  var isConnected: Bool { get }
  /// A live terminal pane of the engine.
  func isTerminal(_ paneId: String) -> Bool
  func hasStream(_ paneId: String) -> Bool
  /// A single-pane screen shows this pane, on the output sink that follows the selection.
  func isShownAlone(_ paneId: String) -> Bool
  /// Asks the engine for the pane's screen from its tail; the output goes to the pane's sink.
  func subscribeStream(_ paneId: String) async throws
  func unsubscribeStream(_ paneId: String) async throws
  /// Forgets the pane's stream, its in-flight request and its sink.
  func dropStream(_ paneId: String)
  func run(_ action: @escaping @MainActor () async throws -> Void)
}

/// The terminal views of a paired device that show a pane at the same time, such as the
/// terminals of a pane board. The device used to follow one terminal: focusing another pane
/// dropped the previous stream. With several views on screen, a stream stays while any view
/// presents its pane, whatever the focus, and goes when the last one goes. This is the one place
/// that rule lives.
///
/// Views are counted by owner, so two views of one pane (a card rebuilt before the old one is
/// taken down, a board that gave way to the single-pane screen) never end each other's stream.
@MainActor final class TerminalPresenters {
  private weak var control: TerminalStreamControl?
  private var owners: [String: Set<ObjectIdentifier>] = [:]

  init(control: TerminalStreamControl) {
    self.control = control
  }

  /// The panes a view presents now.
  var paneIds: Set<String> { Set(owners.keys) }

  func isPresented(_ paneId: String) -> Bool { owners[paneId]?.isEmpty == false }

  /// A view shows `paneId` and has claimed the pane's output sink. The pane's screen is asked
  /// for again even when a stream exists, because the new view starts empty: a replay resets and
  /// refills it, and goes to the newest sink. Without a connection nothing is asked; the
  /// connection's `resubscribe` does it.
  func attach(_ owner: AnyObject, paneId: String) {
    owners[paneId, default: []].insert(ObjectIdentifier(owner))
    subscribeIfPossible(paneId)
  }

  /// A view stopped showing `paneId`. The stream goes with the last view, unless a single-pane
  /// screen has taken the pane over: that screen subscribed on its own, and ending the stream
  /// now would end its output.
  func detach(_ owner: AnyObject, paneId: String) {
    guard owners[paneId]?.remove(ObjectIdentifier(owner)) != nil else { return }
    guard owners[paneId]?.isEmpty == true else { return }
    owners.removeValue(forKey: paneId)
    guard let control, !control.isShownAlone(paneId) else { return }
    control.dropStream(paneId)
    guard control.isConnected, control.isTerminal(paneId) else { return }
    control.run { try await control.unsubscribeStream(paneId) }
  }

  /// After a connection is made: every pane a view presents gets its stream again.
  func resubscribe() async throws {
    guard let control else { return }
    for paneId in paneIds.sorted() where !control.hasStream(paneId) && control.isTerminal(paneId) {
      try await control.subscribeStream(paneId)
    }
  }

  private func subscribeIfPossible(_ paneId: String) {
    guard let control, control.isConnected, control.isTerminal(paneId) else { return }
    control.run { try await control.subscribeStream(paneId) }
  }
}

extension EngineClient: TerminalStreamControl {
  /// A gap notice changes when a gap does, not when a chunk arrives.
  func syncGapTexts() {
    if terminalGapTexts != terminalStreams.gapTextByPane {
      terminalGapTexts = terminalStreams.gapTextByPane
    }
  }
  var isConnected: Bool { connected }
  func isTerminal(_ paneId: String) -> Bool {
    panes.contains { $0.paneId == paneId && $0.mode == .terminal }
  }
  func hasStream(_ paneId: String) -> Bool { terminalStreams.contains(paneId) }
  func isShownAlone(_ paneId: String) -> Bool { terminalOutput != nil && selectedPaneId == paneId }
  func subscribeStream(_ paneId: String) async throws {
    try await subscribeWithoutFailingTheSession(paneId)
  }

  /// A terminal the engine refuses, because it closed since the pane list was read, does not end
  /// the session: the failure is logged by its kind and the next terminal is subscribed.
  func subscribeWithoutFailingTheSession(_ paneId: String) async throws {
    do {
      try await subscribe(paneId)
    } catch ClientFailure.remote(let kind, _, _) {
      clientLogger.error("Terminal subscribe refused: \(kind, privacy: .public)")
    }
  }
  func unsubscribeStream(_ paneId: String) async throws {
    // In the line of the subscribes: the end of a stream never overtakes the next one's start.
    _ = try await request(
      .paneStreamUnsubscribe, .object(["paneId": .string(paneId)]), lane: .priority)
  }
  func dropStream(_ paneId: String) { discardTerminalPane(paneId) }
  func run(_ action: @escaping @MainActor () async throws -> Void) { perform(action) }

  /// A terminal view of a board shows `paneId`; it has claimed the pane's output sink.
  func attachBoardTerminal(paneId: String, owner: AnyObject) {
    terminalPresenters.attach(owner, paneId: paneId)
  }

  /// The terminal view of a board went away.
  func detachBoardTerminal(paneId: String, owner: AnyObject) {
    // A newer view may hold the sink; only the view that holds it releases it.
    releaseTerminalOutput(paneId: paneId, owner: owner)
    terminalPresenters.detach(owner, paneId: paneId)
  }

  /// Whether this platform keeps every terminal subscribed, not only those on screen.
  static var followsEveryTerminal: Bool {
    #if os(macOS)
      true
    #else
      false
    #endif
  }

  /// The step of a session after its snapshot, handshake and subscriptions: the connection is
  /// declared up and every surface that shows a pane gets its content. Both platforms take it,
  /// the Mac for the terminals it has a surface for and a paired device for those on screen.
  ///
  /// The selected pane comes first, then the other terminals of the workspace on screen, then the
  /// surfaces of other workspaces. Every subscribe waits for the previous replay to be read
  /// (`TerminalReplayGate`), so the engine never queues more than one tail for the connection, and
  /// no replay of up to 2 MiB parsed on the main actor waits behind fifty of them. A terminal with
  /// no surface yet is not subscribed: its output would go nowhere. It asks for its screen when
  /// its surface appears.
  func settleConnection(followsEveryTerminal: Bool = EngineClient.followsEveryTerminal) async throws
  {
    connectionRevision &+= 1
    (connected, remote.dialling) = (true, false)
    connectionText = ActiveProfile.values.connectedText
    if problemIsLostConnection { problem = nil }
    resumeEditorWrites()
    resumeRenderedViews()
    paneSizes.resume()
    if selectedPaneId == nil, let paneId = selection(in: shownWorkspaceId, keeping: nil) {
      selectedPaneId = paneId
    }
    // Set with the revision, before any suspension, so that the pane's own load finds it.
    let promised = selectedPane?.mode == .writing ? selectedPaneId : nil
    writingPaneReadByConnection = promised
    guard followsEveryTerminal else {
      // A paired device follows its selected terminal and the terminals its views show.
      try await subscribeShownTerminals()
      try await loadSelectedPane(promised: promised)
      return
    }
    // The tmux-style Mac surface keeps every terminal it has current, including hidden ones.
    let (shown, others) = macTerminalsToFollow()
    // `macTerminalsToFollow` puts the selected terminal first when it has a surface.
    let selected = shown.first { $0 == selectedPaneId }
    if let selected { try await subscribeWithoutFailingTheSession(selected) }
    try await loadSelectedPane(promised: promised)
    // A pane that was subscribed meanwhile (the person clicked it) is not replayed again.
    for paneId in shown.filter({ $0 != selected }) + others where connected && !hasStream(paneId) {
      try await subscribeWithoutFailingTheSession(paneId)
    }
  }

  /// `promised` is the writing pane whose own load may have left the read to this connection.
  private func loadSelectedPane(promised: String?) async throws {
    // The selection moved while the streams came back. A pane that already skipped its load is
    // read here; one that has not asked yet reads itself when it does.
    if let promised, promised != selectedPaneId {
      let skipped = writingPaneReadByConnection != promised
      writingPaneReadByConnection = nil
      if skipped, writingDocuments.values.contains(where: { $0.document.file.paneId == promised }) {
        await loadShownWritingPane(promised)
        try Task.checkCancellation()
      }
    }
    guard let pane = selectedPane else { return }
    switch pane.mode {
    case .agent:
      await hydratePresentedAgentPanes([PresentedPane(paneId: pane.paneId, isVisible: true)])
    case .editor: await loadEditorPane(pane.paneId)
    case .writing: await loadShownWritingPane(pane.paneId)
    case .terminal, .web: break
    }
    try Task.checkCancellation()
  }

  /// The terminals the Mac has a surface for: those of the selected workspace, the selected pane
  /// first, and the others.
  private func macTerminalsToFollow() -> (shown: [String], others: [String]) {
    let workspaceId = selectedPane?.workspaceId
    let surfaces = panes.filter { $0.mode == .terminal && hasTerminalSurface($0.paneId) }
    var shown = surfaces.filter { $0.workspaceId == workspaceId }.map(\.paneId)
    let others = surfaces.filter { $0.workspaceId != workspaceId }.map(\.paneId)
    if let selected = selectedPaneId, let index = shown.firstIndex(of: selected) {
      shown.insert(shown.remove(at: index), at: 0)
    }
    return (shown, others)
  }

  /// After the snapshot of a connection: the selected terminal and every terminal a view
  /// presents get their streams. The device subscribes by what is on screen, since the views of
  /// panes that the reconnect did not remove stay where they are and never mount again.
  func subscribeShownTerminals() async throws {
    if let selected = selectedPaneId, isTerminal(selected), !hasStream(selected) {
      try await subscribeWithoutFailingTheSession(selected)
    }
    try await terminalPresenters.resubscribe()
  }

  /// The selection left `old`. A pane's stream is kept while a view still presents it.
  func unsubscribeAfterSelecting(from old: String) async throws {
    guard isTerminal(old), !terminalPresenters.isPresented(old) else { return }
    // Forgotten before the engine answers: a return to the pane meanwhile asks for a new stream.
    terminalSubscriptionsInFlight.removeValue(forKey: old)
    forgetTerminalStream(old)
    try await unsubscribeStream(old)
  }

  /// The agent panes among `paneIds`, as the surfaces `hydratePresentedAgentPanes` loads: every
  /// pane of a board is visible at once, unlike the panes the phone navigates between.
  public func presentedAgents(in paneIds: [String]) -> [PresentedPane] {
    let agents = Set(panes.filter { $0.mode == .agent }.map(\.paneId))
    return paneIds.filter(agents.contains).map { PresentedPane(paneId: $0, isVisible: true) }
  }

  /// Whether `paneId` needs a fresh stream: it has none, or output arrived while no surface took
  /// it.
  func needsTerminalStream(_ paneId: String) -> Bool {
    !terminalStreams.contains(paneId) || terminalsWithDroppedOutput.contains(paneId)
  }

  func subscribe(_ pane: String) async throws {
    if terminalSubscriptionsInFlight[pane] != nil {
      terminalSubscriptionsInFlight[pane] = true
      return
    }
    let revision = connectionRevision
    let flight = replayGate.beginFlight(for: pane)
    terminalSubscriptionsInFlight[pane] = false
    defer {
      if connectionRevision == revision, replayGate.endFlight(flight, for: pane) {
        terminalSubscriptionsInFlight.removeValue(forKey: pane)
      }
    }
    while true {
      // The tail is queued by the engine for this connection, up to `ProtocolLimits.tailBytes`;
      // the next subscribe waits until this one's replay has been read.
      guard let turn = await replayGate.enter() else { throw ClientFailure.disconnected }
      defer { replayGate.leave(turn) }
      // The pane may have closed, changed, or been left while this subscribe waited for its turn.
      guard isTerminal(pane),
        replayGate.isCurrentFlight(flight, for: pane),
        terminalSubscriptionsInFlight[pane] != nil
      else { return }
      terminalsWithDroppedOutput.remove(pane)
      replayGate.expectReplay(of: pane)
      // One subscribe at a time (`replayGate`), and the stream is what the screen shows: it does
      // not wait in the line of loads.
      _ = try await request(
        .paneStreamSubscribe, .object(["paneId": .string(pane), "from": .string("tail")]),
        lane: .priority)
      if terminalStreams.contains(pane) { await replayGate.awaitReplayEnd(of: pane, turn: turn) }
      try Task.checkCancellation()
      guard connectionRevision == revision,
        replayGate.isCurrentFlight(flight, for: pane),
        terminalSubscriptionsInFlight[pane] == true,
        terminalsWithDroppedOutput.contains(pane),
        connected, isTerminal(pane)
      else { return }
      terminalSubscriptionsInFlight[pane] = false
    }
  }
  public func refreshTerminal() {
    guard let pane = selectedPaneId, selectedPane?.mode == .terminal, connected else { return }
    perform { try await self.subscribe(pane) }
  }
  public func refreshTerminal(_ paneId: String) {
    guard connected, isTerminal(paneId), needsTerminalStream(paneId) else { return }
    perform { try await self.subscribe(paneId) }
  }
  /// Replays the screen of `paneId` (the selected one when nil) after its view changed its grid:
  /// once the program has the new size, and again when a replay for the old one is being read.
  func redrawTerminal(_ paneId: String?) {
    guard let pane = paneId ?? selectedPaneId else { return }
    perform {
      while let resize = self.resizeTasks[pane] { await resize.value }
      guard self.connected, self.isTerminal(pane) else { return }
      self.terminalsWithDroppedOutput.insert(pane)
      try await self.subscribe(pane)
    }
  }
  public func gapText(for paneId: String) -> String? { terminalGapTexts[paneId] }
  func claimTerminalOutput(
    owner: AnyObject, sizes: TerminalOutputSinks.Sizes? = nil,
    sink: @escaping (Data, Bool) -> Void
  ) {
    let isNew = terminalSinks.claimSelected(owner: owner, sizes: sizes, sink: sink)
    if let selectedPaneId, isNew { noteReplacedSurface(selectedPaneId) }
  }
  /// The first part of the replay being read went to another surface, or to none: the new one is
  /// owed a whole one.
  private func noteReplacedSurface(_ paneId: String) {
    if terminalSubscriptionsInFlight[paneId] != nil { terminalsWithDroppedOutput.insert(paneId) }
  }
  func releaseTerminalOutput(owner: AnyObject) { terminalSinks.releaseSelected(owner: owner) }
  func claimTerminalOutput(
    paneId: String, owner: AnyObject, sizes: TerminalOutputSinks.Sizes? = nil,
    sink: @escaping (Data, Bool) -> Void
  ) {
    if terminalSinks.claim(paneId: paneId, owner: owner, sizes: sizes, sink: sink) {
      noteReplacedSurface(paneId)
    }
  }
  /// Whether `owner` held the pane's sink, which is now released.
  @discardableResult func releaseTerminalOutput(paneId: String, owner: AnyObject) -> Bool {
    terminalSinks.release(paneId: paneId, owner: owner)
  }
  func deliverTerminalOutput(to paneId: String, bytes: Data, reset: Bool) {
    let taken = terminalSinks.deliver(
      to: paneId, bytes: bytes, reset: reset, selectedPaneId: selectedPaneId)
    if !taken && !bytes.isEmpty { terminalsWithDroppedOutput.insert(paneId) }
  }
  /// Delivers output, telling its surface where the size it was written at changes.
  func deliverTerminalOutput(_ delivery: TerminalStreamDelivery) {
    var rest = delivery.bytes
    for change in delivery.sizes {
      let head = rest.prefix(max(0, change.at - (delivery.bytes.count - rest.count)))
      if !head.isEmpty {
        deliverTerminalOutput(to: delivery.paneId, bytes: Data(head), reset: false)
        rest = rest.dropFirst(head.count)
      }
      tellTerminalSize(
        delivery.isReplay ? .replayed(change.grid) : .live(change.grid), paneId: delivery.paneId)
    }
    deliverTerminalOutput(to: delivery.paneId, bytes: Data(rest), reset: false)
  }
  func tellTerminalSize(_ size: TerminalOutputSize, paneId: String) {
    terminalSinks.tell(size, paneId: paneId, selectedPaneId: selectedPaneId)
  }
  var terminalOutputSinkCount: Int { terminalSinks.count }
  /// The pane's stream is gone: a subscribe waiting for its replay stops waiting.
  func forgetTerminalStream(_ paneId: String) {
    terminalStreams.remove(paneId)
    replayGate.cancelWait(paneId)
  }
  /// Whether something shows the pane's output: a surface that claimed it, or the one sink that
  /// follows the selection (a paired device's screen, which a Mac build of the client also has).
  func hasTerminalSurface(_ paneId: String) -> Bool {
    terminalSinks.hasSink(paneId) || (paneId == selectedPaneId && terminalOutput != nil)
  }

  func discardTerminalPane(_ paneId: String) {
    terminalStreams.remove(paneId)
    terminalSubscriptionsInFlight.removeValue(forKey: paneId)
    terminalsWithDroppedOutput.remove(paneId)
    replayGate.cancelWait(paneId)
    terminalSinks.remove(paneId)
    resizeTasks.removeValue(forKey: paneId)?.cancel()
    resizeGenerations.removeValue(forKey: paneId)
    #if os(macOS)
      terminalViewRegistry.remove(paneId)
    #endif
  }
  public func input(_ data: Data) {
    guard let pane = selectedPaneId else { return }
    input(data, paneId: pane)
  }
  func input(_ data: Data, paneId pane: String) {
    guard selectedPaneId == pane else { return }
    type(data, into: pane)
  }
  /// Queues `data` for a terminal pane's `pane.input`, the one way anything is typed into it.
  /// False when nothing was queued: no connection, which the person is told, no such terminal, or
  /// too much waiting.
  @discardableResult
  func type(_ data: Data, into pane: String) -> Bool {
    guard !data.isEmpty else { return false }
    guard connected else {
      // A terminal also sends on its own (a focus report, the answer to a query), always from an
      // escape on: only what the person typed is worth words.
      if data.first != 0x1B { tell(ClientFailure.disconnected) }
      return false
    }
    guard panes.contains(where: { $0.paneId == pane && $0.mode == .terminal }) else { return false }
    let queued = terminalInput.enqueue(data, paneId: pane)
    if !queued { problem = "Input is too large. Wait for the keyboard queue to empty." }
    return queued
  }
  public func resize(cols: Int, rows: Int) {
    guard let pane = selectedPaneId else { return }
    resize(paneId: pane, cols: cols, rows: rows)
  }
  func resize(paneId pane: String, cols: Int, rows: Int) {
    guard connected, panes.contains(where: { $0.paneId == pane && $0.mode == .terminal }),
      cols > 0, rows > 0
    else { return }
    resizeTasks[pane]?.cancel()
    let generation = resizeGenerations[pane, default: 0] &+ 1
    resizeGenerations[pane] = generation
    resizeTasks[pane] = Task {
      do {
        try await Task.sleep(for: .milliseconds(100))
        _ = try await mutation(
          .paneResize,
          PaneResizeParams(
            paneId: pane,
            cols: UInt32(min(cols, 1000)), rows: UInt32(min(rows, 1000)),
            idempotencyKey: UUID().uuidString))
      } catch is CancellationError {} catch {
        if !absorbMissingPane(pane, error) { tell(error) }
      }
      if resizeGenerations[pane] == generation {
        resizeTasks.removeValue(forKey: pane)
        resizeGenerations.removeValue(forKey: pane)
      }
    }
  }
}

/// The paired device's size of a pane (contract 28, section 6).
extension EngineClient: PaneSizeControl {
  var canClaimPaneSizes: Bool { connected && pairedDevice }

  func claimPaneSize(_ paneId: String, _ grid: TerminalGrid) async throws {
    _ = try await mutation(
      .paneSizeClaim,
      PaneSizeClaimParams(
        paneId: paneId, cols: UInt32(grid.cols), rows: UInt32(grid.rows),
        idempotencyKey: UUID().uuidString))
  }

  func releasePaneSize(_ paneId: String) async throws {
    _ = try await mutation(
      .paneSizeRelease,
      PaneSizeReleaseParams(paneId: paneId, idempotencyKey: UUID().uuidString))
  }

  func paneSizeHeldElsewhere(_ pane: Pane?) -> Bool {
    guard let holder = pane?.sizedBy else { return false }
    return holder.deviceId != connectionActor?.deviceId
  }

  func paneSizeHeldElsewhere(_ paneId: String) -> Bool {
    paneSizeHeldElsewhere(pane(paneId))
  }

  func paneSizeHeldHere(_ paneId: String) -> Bool {
    guard let holder = pane(paneId)?.sizedBy else { return false }
    return holder.deviceId == connectionActor?.deviceId
  }

  /// The size-holder chip for `paneId`, when it is a terminal pane held by another device.
  public func paneSizeChip(for paneId: String) -> PaneSizeClaims.Chip? {
    guard let pane = pane(paneId), pane.mode == .terminal,
      paneSizeHeldElsewhere(paneId), let holder = pane.sizedBy
    else { return nil }
    return PaneSizeClaims.Chip(device: holder.name, releasing: releasingPaneSizes.contains(paneId))
  }

  /// Releases another device's size hold on `paneId` once; a second call in flight sends nothing.
  @discardableResult
  public func takeBackPaneSize(_ paneId: String) -> Bool {
    guard connected, pane(paneId)?.mode == .terminal, paneSizeHeldElsewhere(paneId),
      !releasingPaneSizes.contains(paneId)
    else { return false }
    releasingPaneSizes.insert(paneId)
    Task {
      defer { releasingPaneSizes.remove(paneId) }
      do { try await releasePaneSize(paneId) } catch is CancellationError {} catch { tell(error) }
    }
    return true
  }
}
