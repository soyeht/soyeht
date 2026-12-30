import Foundation
import SoyehtProtocol

/// How a pane leaves this client's replica, and what a failed load of it raises. A pane the engine
/// closed, or says it does not hold, simply drops out: nothing is raised to the person, and a late
/// event or answer about it never brings it back or asks the engine about it again. A load nobody
/// asked for (a pane's replica read again after one of its events, the beat of a draft, the
/// hydration of the panes a window shows after a connection, the sources of the composer's "/"
/// list, the subscription of a terminal that arrives) settles its failure in `settleUnrequested`;
/// a person's own action (`perform`) keeps its alert.
extension EngineClient {
  /// Whether the engine answered that what a request named does not exist.
  static func isNotFound(_ error: Error) -> Bool {
    guard case ClientFailure.remote(let kind, _, _) = error else { return false }
    return kind == ErrorKind.not_found.rawValue
  }

  /// Handles the failure of a request about `paneId`. When the engine says the pane is gone, it
  /// is dropped without a message and the result is true; any other failure is left to the caller.
  func absorbMissingPane(_ paneId: String, _ error: Error) -> Bool {
    guard Self.isNotFound(error) else { return false }
    removePane(paneId)
    return true
  }

  /// The one way a pane enters the replica: a pane closed since the last snapshot is refused.
  @discardableResult func upsertPane(_ pane: Pane) -> Bool {
    guard !closedPaneIds.contains(pane.paneId) else { return false }
    let known = paneStore.allUntracked.first { $0.paneId == pane.paneId }
    paneStore.upsert(pane)
    if pane.paneId == selectedPaneId {
      if let known {
        // The engine moved the selected pane: the window stays, and the selection stays in it.
        if known.workspaceId != pane.workspaceId {
          moveSelection(
            to: selection(in: windowWorkspaceId ?? known.workspaceId, keeping: pane.paneId))
        }
      } else {
        // A pane can be selected before the engine's event about it arrives.
        workspaceReturns.selected(pane)
        showWorkspace(pane.workspaceId)
      }
    }
    paneSizes.holderChanged(pane.paneId)
    renderedViews.paneChanged(pane)
    return true
  }

  /// Runs a request about `paneId` without waiting for it. A failure becomes the visible
  /// `problem`, except that the engine not holding the pane drops it quietly.
  func perform(onPane paneId: String, _ action: @escaping @MainActor () async throws -> Void) {
    Task {
      do { try await action() } catch {
        if !absorbMissingPane(paneId, error) { tell(error) }
      }
    }
  }

  /// Tells the engine which pane has focus. False when the pane is gone, which drops it.
  func focusEnginePane(_ paneId: String) async throws -> Bool {
    do {
      _ = try await mutation(
        .paneFocus, PaneFocusParams(paneId: paneId, idempotencyKey: UUID().uuidString))
      return true
    } catch {
      if absorbMissingPane(paneId, error) { return false }
      throw error
    }
  }

  /// A workspace the engine closed leaves with its layout and what its editor said.
  func forgetWorkspace(_ workspaceId: String?) {
    guard let workspaceId else { return }
    closedWorkspaceIds.insert(workspaceId)
    paneLayouts.remove(workspaceId: workspaceId)
    editorWorkspace.refusals[workspaceId] = nil
    editorWorkspace.missingFolders.remove(workspaceId)
    projectTrust.forget(workspaceId)
    avatars.forget(workspaceId)
    workspaceReturns.forget(workspaceId: workspaceId)
    paneStore.forgetWorkspace(workspaceId)
    attentionTracker.forgetWorkspace(workspaceId)
    slashSources.forgetWorkspace(workspaceId)
    tasks.removeAll { $0.workspaceId == workspaceId }
    for key in taskDetails.keys where key.workspaceId == workspaceId {
      taskDetails.removeValue(forKey: key)
    }
    attentionByWorkspace.removeValue(forKey: workspaceId)
    for key in taskCommentDrafts.keys where key.workspaceId == workspaceId {
      taskCommentDrafts.removeValue(forKey: key)
    }
  }

  /// Forgets the workspaces and panes a snapshot no longer has. One that is open and has no pane
  /// stays: a view on the screen reads it.
  func retainSnapshot(workspaceIds: Set<String>, paneIds: Set<String>) {
    paneStore.retainWorkspaces(workspaceIds)
    attentionTracker.retainWorkspaces(workspaceIds)
    slashSources.retainOnly(workspaceIds: workspaceIds, paneIds: paneIds)
    for key in taskCommentDrafts.keys where !workspaceIds.contains(key.workspaceId) {
      taskCommentDrafts.removeValue(forKey: key)
    }
  }

  /// Forgets a pane and everything this client kept for it. When it was selected, the selection
  /// moves to the pane to return to in the workspace on screen, or to none: never to a pane of
  /// another workspace, which the person cannot see.
  func removePane(_ paneId: String?) {
    guard let paneId else { return }
    closedPaneIds.insert(paneId)
    avatarPanes.close(paneId)
    renderedViews.remove(paneId)
    paneSizes.forget(paneId)
    let closing = pane(paneId)
    let shown = selectedPaneId == paneId ? shownWorkspaceId : nil
    paneStore.remove(paneId)
    workspaceReturns.forget(paneId: paneId)
    // The last tab closing leaves the empty editor place, which has no file to explain.
    if let closing, closing.mode == .editor,
      !panes.contains(where: { $0.mode == .editor && $0.workspaceId == closing.workspaceId })
    {
      editorWorkspace.refusals[closing.workspaceId] = nil
    }
    drafts.discard(paneId)
    paneFaces.forget(paneId)
    discardTerminalPane(paneId)
    // Only a pane that is gone ends its input: a view going away (a tab or workspace switch)
    // does not cut off a paste that is still on its way.
    terminalInput.cancel(paneId: paneId)
    discardAgentPane(paneId)
    agentTranscriptRevisions.removeValue(forKey: paneId)
    agentSessionStarts.removeValue(forKey: paneId)
    agentTranscriptLoadsInFlight.removeValue(forKey: paneId)
    slashSources.forgetPane(paneId)
    discardEditorPane(paneId)
    discardWritingPane(paneId)
    discardWebPane(paneId)
    guard selectedPaneId == paneId else { return }
    moveSelection(to: selection(in: shown, keeping: nil))
  }

  /// Settles the failure of a load nobody asked for. A failure that says the connection failed (a
  /// request whose deadline passed, a connection that was lost, a line of requests that is full:
  /// `ClientFailure.isTransient`) is logged, once for each `kind`, `key` and kind of failure in a
  /// run, and never shown: a modal over the window takes the keys of the person typing (the Return
  /// that was to send a prompt dismisses it), `connectionText` already shows the connection and the
  /// app reconnects, and the next event or connection loads it again. Any other failure is shown,
  /// as it was.
  ///
  /// Nothing retries a load that failed this way while the connection stays up, so a pane whose
  /// read it was (`rereading`) is marked stale: the next view of it, or its next event, reads it
  /// again.
  func settleUnrequested(
    _ error: any Error, kind: String, key: String, rereading paneId: String? = nil
  ) {
    guard let failure = error as? ClientFailure, failure.isTransient else {
      tell(error)
      return
    }
    ClientDiagnostics.reportOnce(
      "unrequested_\(kind)_failed", key: key + "\u{0}" + failure.kindName, error: failure)
    quietFailures += 1
    if let paneId { agentPanes.markStale(paneId) }
  }

  /// Runs a load that an engine event started, without waiting for it: a failure settles as above.
  func performUnrequested(
    kind: String, key: String, _ action: @escaping @MainActor () async throws -> Void
  ) {
    Task {
      do { try await action() } catch { settleUnrequested(error, kind: kind, key: key) }
    }
  }

  /// Runs a refresh of a pane that nobody asked for, without waiting for it: a failure settles as
  /// above, and the engine not holding the pane drops it quietly (as `perform(onPane:)` does).
  /// With `coalescing`, refreshes with the same key do not pile up: one runs, and one more waits
  /// for it and reads what the engine holds then (`ReadFlights`).
  func refresh(
    onPane paneId: String, kind: String = "pane_refresh", rereading: Bool = false,
    coalescing key: String? = nil, _ action: @escaping @MainActor () async throws -> Void
  ) {
    let load: @MainActor () async -> Void = { [self] in
      do { try await action() } catch {
        if !absorbMissingPane(paneId, error) {
          settleUnrequested(
            error, kind: kind, key: paneId, rereading: rereading ? paneId : nil)
        }
      }
    }
    if let key {
      readFlights.run(key, load)
    } else {
      Task { await load() }
    }
  }

  /// The transcript of an agent pane read again after an event of it.
  func refreshAgent(_ paneId: String, replacing: Bool = false) {
    let kind = replacing ? "replace" : "merge"
    refresh(
      onPane: paneId, rereading: true,
      coalescing: "\(RequestMethod.paneTranscript.rawValue):\(kind):\(paneId)"
    ) { try await self.loadAgentPane(paneId, replacing: replacing) }
  }

  /// Reads the pane's transcript now when a view shows it, and when it is shown otherwise. A turn
  /// that starts or ends asks for it: the person's message enters the transcript as its turn starts,
  /// and no `pane.update` carries it (contract 04, R17).
  func readShownAgent(_ paneId: String) {
    if agentPanes.isShown(paneId) { refreshAgent(paneId) } else { agentPanes.markStale(paneId) }
  }

  /// The engine dropped the pane's transcript: the view is emptied, then read again.
  func dropConversation(_ paneId: String) {
    // What streamed before the reset is written first, so it is dropped with the rest.
    partials.flush()
    agentPanes.update(paneId) {
      $0.notice = nil
      $0.clearConversation()
    }
    agentSessionStarts[paneId, default: 0] &+= 1
    refreshAgent(paneId, replacing: true)
  }

  typealias WaitingPrompts = (items: [PromptItem], paused: Bool)

  /// Reads what an agent pane shows, its waiting list and its transcript, and applies both in one
  /// step, so that a prompt is on screen exactly once.
  func loadAgentPane(_ paneId: String, replacing: Bool) async throws {
    let revision = connectionRevision
    let conversation = agentPanes[paneId]?.conversation ?? 0
    agentPanes.beginRead(paneId)
    // The queue first. A prompt whose turn starts between the two answers is then in both, and the
    // transcript wins; the other way round it would be in neither.
    let waiting: Result<WaitingPrompts, any Error>
    do { waiting = .success(try await readAgentQueue(paneId)) } catch { waiting = .failure(error) }
    let result = try await request(
      .paneTranscript,
      .encoded(PaneTranscriptParams(paneId: paneId, limit: ClientPolicy.pageSizeTranscript))
    )
    .decoded(PaneTranscriptResult.self)
    guard connected && connectionRevision == revision,
      panes.contains(where: { $0.paneId == paneId && $0.mode == .agent })
    else { return }
    // A conversation started over while the page was on its way is read again by its event.
    guard (agentPanes[paneId]?.conversation ?? 0) == conversation else { return }
    partials.flush()
    // In one step, so that a prompt goes from the waiting list to the transcript with no frame
    // that shows it twice or not at all.
    agentPanes.update(paneId) {
      $0.mergeTranscriptPage(result, replacing: replacing)
      switch waiting {
      case .success(let read): $0.setQueue(read)
      case .failure: $0.setQueue(($0.queue, $0.queuePaused))
      }
    }
    _ = try waiting.get()
    // The pane is read when its queue is too: a failed queue read leaves it for the next one.
    agentPanes.finishRead(paneId)
    if connected && connectionRevision == revision { agentTranscriptRevisions[paneId] = revision }
  }

  /// Reads the waiting list alone. A prompt that left it has started or was removed, and only the
  /// transcript says which: the list shown stays until both are read.
  func loadAgentQueue(_ paneId: String) async throws {
    let waiting = try await readAgentQueue(paneId)
    let listed = Set(waiting.items.map(\.promptId))
    if agentPanes[paneId]?.queue.allSatisfy({ listed.contains($0.promptId) }) ?? true {
      agentPanes.update(paneId) { $0.setQueue(waiting) }
    } else {
      readShownAgent(paneId)
    }
  }

  private func readAgentQueue(_ paneId: String) async throws -> WaitingPrompts {
    var cursor: String?
    var items: [PromptItem] = []
    var paused = false
    repeat {
      let result = try await request(
        .paneQueueList,
        .encoded(
          PaneQueueListParams(paneId: paneId, cursor: cursor, limit: ClientPolicy.pageSizeQueue))
      )
      .decoded(PaneQueueListResult.self)
      items.append(contentsOf: result.items)
      paused = result.paused ?? false
      cursor = result.nextCursor
    } while cursor != nil && items.count < ClientPolicy.capsWaitingMessages
    return (items, paused)
  }

  func olderTranscriptParams(_ paneId: String) -> PaneTranscriptParams? {
    guard let before = agentPanes[paneId]?.nextTranscriptCursor else { return nil }
    return PaneTranscriptParams(
      paneId: paneId, before: before, limit: ClientPolicy.pageSizeTranscript)
  }

  public func loadOlderAgentMessages(_ paneId: String) {
    guard let params = olderTranscriptParams(paneId) else { return }
    let conversation = agentPanes[paneId]?.conversation
    perform(onPane: paneId) {
      let result = try await self.request(
        .paneTranscript,
        .encoded(params)
      )
      .decoded(PaneTranscriptResult.self)
      // Earlier messages of a conversation started over meanwhile are gone with it.
      guard self.agentPanes[paneId]?.conversation == conversation else { return }
      self.partials.flush()
      self.agentPanes.update(paneId) { $0.mergeTranscriptPage(result, replacing: false) }
    }
  }

  func refreshAgentQueue(_ paneId: String) {
    refresh(
      onPane: paneId, kind: "queue_refresh", rereading: true,
      coalescing: "\(RequestMethod.paneQueueList.rawValue):\(paneId)"
    ) { try await self.loadAgentQueue(paneId) }
  }

  /// The beat that says the person is typing in this pane (the engine holds an agent's queue while
  /// it is). It repeats while they type, so a beat that fails is never shown: the next one says it
  /// again. The engine refuses it (`pane_busy`) while the pane's harness switch runs, and an alert
  /// for that told the person the switch had failed when it had not. A failure is logged once and
  /// counted; the engine not holding the pane drops it quietly.
  public func setDraft(_ paneId: String, active: Bool) {
    Task { @MainActor in
      do {
        _ = try await self.mutation(
          .paneDraft,
          PaneDraftParams(
            paneId: paneId, active: active, idempotencyKey: UUID().uuidString))
      } catch {
        guard !absorbMissingPane(paneId, error) else { return }
        let kind = (error as? ClientFailure)?.kindName ?? "other"
        ClientDiagnostics.reportOnce(
          "draft_beat_failed", key: paneId + "\u{0}" + kind, error: error)
        quietFailures += 1
      }
    }
  }
}
