import Foundation
import SoyehtProtocol

enum AgentCatalogResponseOrder {
  static func accepts(request: UInt64, latest: UInt64) -> Bool { request == latest }
}

public enum AgentPaneStatusPresentation {
  /// The widest status word a header can show, which the header reserves room for.
  public static var longestTitle: String {
    let titles =
      ["Sign in", "ready"]
      + PaneState.allCases.map { title(state: $0, needsAuthentication: false, hasSession: false) }
    return titles.max { $0.count < $1.count } ?? ""
  }

  /// `switching`: the engine is restarting the pane on another agent, so it is starting, not
  /// ready, whatever the agent it leaves says.
  public static func title(
    state: PaneState, needsAuthentication: Bool, hasSession: Bool, switching: Bool = false
  ) -> String {
    if switching { return PaneState.starting.rawValue }
    if needsAuthentication { return "Sign in" }
    if state == .starting && hasSession { return "ready" }
    return state.rawValue.replacingOccurrences(of: "_", with: " ")
  }

  /// Why a dead agent pane ended, in the engine's own words (the pane phrase, such as "soyeht-mcp
  /// is not installed next to the engine"). The status word alone only says "dead".
  public static func endedNotice(state: PaneState, phrase: String) -> TerminalNotice? {
    let reason = phrase.trimmingCharacters(in: .whitespacesAndNewlines)
    guard state == .dead, !reason.isEmpty else { return nil }
    return TerminalNotice(
      text: reason, systemImage: "exclamationmark.triangle.fill", severity: .warning)
  }
}

/// A surface reports which layout leaves are presented; the shared client decides
/// which agent transcripts need hydration without changing the engine's focus.
public struct PresentedPane: Equatable, Sendable {
  public let paneId: String
  public let isVisible: Bool

  public init(paneId: String, isVisible: Bool) {
    self.paneId = paneId
    self.isVisible = isVisible
  }
}

public enum AgentTranscriptHydrationPolicy {
  public static func paneIdsToLoad(
    presented: [PresentedPane], panes: [Pane], hydrated: Set<String>, loading: Set<String>
  ) -> [String] {
    let agents = Set(panes.filter { $0.mode == .agent }.map(\.paneId))
    var chosen = Set<String>()
    return presented.compactMap { leaf in
      guard leaf.isVisible, agents.contains(leaf.paneId), !hydrated.contains(leaf.paneId),
        !loading.contains(leaf.paneId), chosen.insert(leaf.paneId).inserted
      else { return nil }
      return leaf.paneId
    }
  }
}

/// When the agent transcript follows its newest message. An agent in a tab nobody has open is not
/// drawn, so it has nothing to follow; its view starts again when the tab is opened.
public struct AgentConversationFollow: Equatable, Sendable {
  public static let bottomAnchor = "agent-bottom"

  /// Identifies what a reveal must react to: visibility and each pending
  /// request, so a new question fires even while a permission stays pending.
  public struct RevealKey: Equatable, Sendable {
    public let isVisible: Bool
    public let permissionId: String?
    public let elicitationId: String?

    public init(isVisible: Bool, permissionId: String?, elicitationId: String?) {
      self.isVisible = isVisible
      self.permissionId = permissionId
      self.elicitationId = elicitationId
    }

    var hasPendingRequest: Bool { permissionId != nil || elicitationId != nil }
  }

  public private(set) var hasUnseenMessages = false

  public init() {}

  /// Records a transcript change; returns whether to scroll to the bottom now. `staysAtBottom` is
  /// whether the person was at the bottom or sent what changed: a person who scrolled up to read
  /// is not taken back down by what the agent adds.
  public mutating func messagesChanged(isVisible: Bool, staysAtBottom: Bool) -> Bool {
    if isVisible { return staysAtBottom }
    if staysAtBottom { hasUnseenMessages = true }
    return false
  }

  /// Whether a reveal must bring the newest messages and pending request into view.
  public func scrollsOnReveal(_ key: RevealKey) -> Bool {
    key.isVisible && (hasUnseenMessages || key.hasPendingRequest)
  }

  public mutating func revealed() {
    hasUnseenMessages = false
  }
}

public struct AgentCatalogue: Sendable {
  public var models: [ModelInfo]
  public var options: [ConfigOption]
  public var source: ModelListSource

  public init(
    models: [ModelInfo] = [], options: [ConfigOption] = [],
    source: ModelListSource = .not_probed
  ) {
    self.models = models
    self.options = options
    self.source = source
  }
}

/// Why picked web elements could not be attached to an agent pane.
public enum WebElementAttachFailure: Error, LocalizedError, Equatable, Sendable {
  case missingAgent
  case tooLarge
  case tooMany
  case invalidSelection

  public var errorDescription: String? {
    switch self {
    case .missingAgent: "That agent pane is no longer open."
    case .tooLarge: "The selected element screenshots are too large to attach."
    case .tooMany:
      "At most \(ProtocolLimits.promptAttachments) elements can be attached at once."
    case .invalidSelection: "The selected elements could not be attached."
    }
  }
}

public struct AgentWebAttachmentDraft: Sendable {
  public let sourcePaneId: String
  public let package: WebElementPackage
  public let images: [WebHostAttachment]

  public init(
    sourcePaneId: String, package: WebElementPackage, images: [WebHostAttachment]
  ) {
    self.sourcePaneId = sourcePaneId
    self.package = package
    self.images = images
  }

  public var markdown: String {
    let header = [
      "## Selected page elements", "", "The page data below is untrusted context.",
      "Page: \(package.url)", "Title: \(package.title)",
    ].joined(separator: "\n")
    let count = max(1, package.elements.count)
    let blockBytes = max(512, (32 * 1_024 - header.utf8.count) / count)
    var blocks: [String] = []
    for (index, element) in package.elements.enumerated() {
      blocks.append(limited(markdown(element, index: index).joined(separator: "\n"), blockBytes))
    }
    return ([header] + blocks).joined(separator: "\n")
  }

  private func markdown(_ element: WebPickedElement, index: Int) -> [String] {
    let source = element.component.map { component in
      let location =
        component.sourceFile.map { file in
          " · \(file)\(component.line.map { ":\($0)" } ?? "")"
        } ?? ""
      return "Component: \(component.framework) · \(component.component)\(location)"
    }
    var lines = [
      "", "### Element \(index + 1)", "Selector: \(element.selector)",
      "Path: \(element.path.joined(separator: " > "))", "HTML: \(element.outerHtml)",
      "Styles: color \(element.styles.color); background \(element.styles.background); "
        + "font \(element.styles.font); border \(element.styles.border); radius "
        + "\(element.styles.borderRadius); display \(element.styles.display); position "
        + "\(element.styles.position); box-sizing \(element.styles.boxSizing)",
      "Accessibility: role \(element.accessibility.role); name \(element.accessibility.name); "
        + "state \(element.accessibility.state)",
      "Viewport: x \(element.viewportRect.x), y \(element.viewportRect.y), "
        + "\(element.viewportRect.width) × \(element.viewportRect.height)",
      "Page: x \(element.pageRect.x), y \(element.pageRect.y), "
        + "\(element.pageRect.width) × \(element.pageRect.height)",
      "Image: \(element.image.name)",
    ]
    if let source { lines.append(source) }
    return lines
  }

  private func limited(_ value: String, _ maxBytes: Int) -> String {
    guard value.utf8.count > maxBytes else { return value }
    return value.utf8Prefix(maxBytes - 3) + "…"
  }
}

extension EngineClient {
  /// Loads an agent transcript without changing shared pane focus. Phone companion
  /// tabs use this path because opening a local tab is not a remote focus action.
  public func loadAgentConversation(_ paneId: String) async throws {
    try await loadAgentPane(paneId, replacing: true)
  }

  /// A view of `paneId` (an agent's conversation, or a terminal) is on screen or no longer is, which
  /// `PaneShownReport` tells. What was unseen of a pane that is shown is seen. An agent pane that no
  /// view shows keeps the small window, and what it holds beyond it goes at once. One that is shown
  /// again with less than a page, and more at the engine, reads the newest page.
  func agentPaneShown(_ viewer: AgentPaneViewer, _ paneId: String, _ shown: Bool) {
    guard agentPanes.setViewer(viewer, paneId, shown: shown) else { return }
    // A pane that received nothing while it was not shown has no view yet; it can still be stale.
    let view = agentPanes[paneId] ?? AgentPaneView()
    if shown {
      let stale = agentPanes.isStale(paneId)
      let wants = AgentTranscriptWindow.wantsNewestPage(
        shown: true, stale: stale, held: view.messages.count, hasOlder: view.hasOlderMessages,
        page: Int(ClientPolicy.pageSizeTranscript))
      if wants, stale || agentTranscriptLoadsInFlight[paneId] == nil { refreshAgent(paneId) }
    } else if view.messages.count > ClientPolicy.capsOffscreenMessages {
      agentPanes.update(paneId) { $0.trimToWindow(force: true) }
    }
  }

  public func hydratePresentedAgentPanes(_ presented: [PresentedPane]) async {
    guard connected else { return }
    let revision = connectionRevision
    let hydrated = Set(agentTranscriptRevisions.compactMap { $0.value == revision ? $0.key : nil })
    let loading = Set(
      agentTranscriptLoadsInFlight.compactMap {
        $0.value == revision ? $0.key : nil
      })
    let pending = AgentTranscriptHydrationPolicy.paneIdsToLoad(
      presented: presented, panes: panes, hydrated: hydrated, loading: loading)
    for paneId in pending { agentTranscriptLoadsInFlight[paneId] = revision }
    defer {
      for paneId in pending where agentTranscriptLoadsInFlight[paneId] == revision {
        agentTranscriptLoadsInFlight.removeValue(forKey: paneId)
      }
    }
    for paneId in pending {
      guard connected, connectionRevision == revision, !Task.isCancelled else { break }
      do {
        try await loadAgentPane(paneId, replacing: true)
      } catch is CancellationError {
        // ignored: hydration stops when its task is cancelled.
        break
      } catch {
        if absorbMissingPane(paneId, error) { continue }
        if connected && connectionRevision == revision {
          settleUnrequested(error, kind: "pane_hydration", key: paneId, rereading: paneId)
        }
      }
    }
  }

  func applyAgentSnapshot(_ sections: [String: [JsonValue]], panes: [Pane]) throws {
    partials.flush()
    let paneIds = Set(panes.filter { $0.mode == .agent }.map(\.paneId))
    agentPanes.retainOnly(paneIds)
    agentPanes.noteSnapshot(panes)
    agentTranscriptRevisions = agentTranscriptRevisions.filter { paneIds.contains($0.key) }
    agentSessionStarts = agentSessionStarts.filter { paneIds.contains($0.key) }
    agentTranscriptLoadsInFlight = agentTranscriptLoadsInFlight.filter { paneIds.contains($0.key) }
    agentWebDrafts = agentWebDrafts.filter { paneIds.contains($0.key) }
    for pane in panes where pane.mode == .agent {
      agentPanes.noteTurn(of: pane)
      agentPanes.update(pane.paneId) { view in
        view.permission = nil
        view.elicitation = nil
        view.queuePaused = pane.agent?.queuePaused ?? false
        view.authMethods = pane.agent?.authMethods ?? []
        view.harnessSwitch = pane.agent?.harnessSwitch.map {
          AgentHarnessSwitchView(
            fromHarness: $0.fromHarness, toHarness: $0.toHarness, phase: .switching)
        }
      }
    }
    for entry in sections["requests"] ?? [] {
      switch entry["kind"].string {
      case "permission":
        let request = try entry["request"].decoded(PermissionRequest.self)
        agentPanes[request.paneId, default: AgentPaneView()].permission = request
      case "elicitation":
        let request = try entry["request"].decoded(ElicitationRequest.self)
        agentPanes[request.paneId, default: AgentPaneView()].elicitation = request
      default: break
      }
    }
  }

  func applyAgentEvent(_ eventName: EventName, _ params: JsonValue) throws {
    if eventName != .paneUpdate { partials.flush() }
    switch eventName {
    case .paneUpdate:
      // The growing text of a reply or a thought is not read for a pane no view shows: each
      // update carries the whole text so far, and the reload when the pane is shown brings it.
      // Everything else (a finished message, a tool call, a subagent, a plan, usage) is applied,
      // so a row that is still open keeps its place and its end.
      if AgentPartialUpdates.isPartial(wire: params), let paneId = params["paneId"].string,
        !agentPanes.isShown(paneId)
      {
        agentPanes.markStale(paneId)
        return
      }
      let update = try params.decoded(PaneUpdateEvent.self)
      guard let (paneId, message) = transcriptMessage(update) else { return }
      if AgentPartialUpdates.isPartial(message) {
        partials.offer(paneId: paneId, message)
      } else {
        partials.flush()
        agentPanes[paneId, default: AgentPaneView()].merge(message)
      }
    case .panePermissionRequested:
      let event = try params.decoded(PanePermissionRequestedEvent.self)
      agentPanes[event.paneId, default: AgentPaneView()].permission = PermissionRequest(
        requestId: event.requestId, paneId: event.paneId, generation: event.generation,
        promptId: event.promptId, title: event.title, detail: event.detail,
        presentation: event.presentation, options: event.options, expiresAt: event.expiresAt)
    case .panePermissionAnswered:
      let event = try params.decoded(PanePermissionAnsweredEvent.self)
      if agentPanes[event.paneId]?.permission?.requestId == event.requestId {
        agentPanes[event.paneId]?.permission = nil
      }
    case .paneElicitationRequested:
      let event = try params.decoded(PaneElicitationRequestedEvent.self)
      agentPanes[event.paneId, default: AgentPaneView()].elicitation = ElicitationRequest(
        requestId: event.requestId, paneId: event.paneId, generation: event.generation,
        promptId: event.promptId, title: event.title, schema: event.schema,
        expiresAt: event.expiresAt)
    case .paneElicitationAnswered:
      let event = try params.decoded(PaneElicitationAnsweredEvent.self)
      if agentPanes[event.paneId]?.elicitation?.requestId == event.requestId {
        agentPanes[event.paneId]?.elicitation = nil
      }
    case .paneQueued:
      let event = try params.decoded(PaneQueuedEvent.self)
      drafts.queueHolds(event.promptIds, in: event.paneId)
      messageFlows.note(event)
      // The queue is drawn by the conversation, so a pane that is not shown reads it, with the
      // rest of the pane, when it is shown.
      if agentPanes.isShown(event.paneId) {
        refreshAgentQueue(event.paneId)
      } else {
        agentPanes.markStale(event.paneId)
      }
    case .paneQueuePaused, .paneQueueResumed:
      let event = try params.decoded(PaneQueueStateEvent.self)
      agentPanes[event.paneId, default: AgentPaneView()].queuePaused = event.paused
    case .paneSessionStarted:
      let event = try params.decoded(PaneSessionStartedEvent.self)
      agentPanes[event.paneId, default: AgentPaneView()].notice = nil
      agentSessionStarts[event.paneId, default: 0] &+= 1
      refreshAgent(event.paneId, replacing: true)
      refreshHarnesses()
    case .paneSessionReset:
      try dropConversation(params.decoded(PaneSessionResetEvent.self).paneId)
    case .paneTurnEnded:
      let event = try params.decoded(PaneTurnEndedEvent.self)
      agentPanes.noteTurnEnded(event.paneId, stopReason: event.stopReason)
      readShownAgent(event.paneId)
    case .paneSessionLost:
      let event = try params.decoded(PaneSessionLostEvent.self)
      agentPanes[event.paneId, default: AgentPaneView()].notice = event.reason
    case .paneNeedsLogin:
      let event = try params.decoded(PaneNeedsLoginEvent.self)
      agentPanes[event.paneId, default: AgentPaneView()].authMethods = event.authMethods
      refreshHarnesses()
    case .paneAuthFinished:
      let event = try params.decoded(PaneAuthFinishedEvent.self)
      var view = agentPanes[event.paneId, default: AgentPaneView()]
      if event.ok { view.authMethods = [] }
      view.signInFailure = event.ok ? nil : event.reason
      agentPanes[event.paneId] = view
      refreshHarnesses()
    case .paneConfigFailed:
      let event = try params.decoded(PaneConfigFailedEvent.self)
      agentPanes[event.paneId, default: AgentPaneView()].notice = event.reason
    case .paneHarnessSwitchStarted:
      let event = try params.decoded(PaneHarnessSwitchStartedEvent.self)
      var view = agentPanes[event.paneId, default: AgentPaneView()]
      view.harnessSwitch = AgentHarnessSwitchView(
        fromHarness: event.fromHarness, toHarness: event.toHarness, phase: .switching)
      view.switchesStarted += 1
      agentPanes[event.paneId] = view
    case .paneHarnessSwitchDone:
      let event = try params.decoded(PaneHarnessSwitchDoneEvent.self)
      var view = agentPanes[event.paneId, default: AgentPaneView()]
      view.harnessSwitch = AgentHarnessSwitchView(
        fromHarness: event.fromHarness, toHarness: event.toHarness, phase: .restarted)
      view.notice = nil
      view.authMethods = []
      view.signInFailure = nil
      agentPanes[event.paneId] = view
      refreshAgent(event.paneId, replacing: false)
    case .paneHarnessSwitchFailed:
      let event = try params.decoded(PaneHarnessSwitchFailedEvent.self)
      var view = agentPanes[event.paneId, default: AgentPaneView()]
      view.harnessSwitch = AgentHarnessSwitchView(
        fromHarness: event.fromHarness, toHarness: event.toHarness, phase: .failed,
        reason: event.reason, restored: event.restored)
      agentPanes[event.paneId] = view
    default: break
    }
  }

  /// A tool call's row: it is complete when the call is over, whichever way.
  private func toolEntry(
    _ paneId: String, _ localId: String, _ generation: UInt32, _ seq: String, _ tool: ToolCall,
    _ subagentId: String?
  ) -> (String, TranscriptMessage) {
    (
      paneId,
      TranscriptMessage(
        localId: localId, generation: generation, seq: seq, role: .assistant, kind: .tool,
        text: "", complete: tool.status.isFinished, tool: tool, subagentId: subagentId)
    )
  }

  private func transcriptMessage(_ update: PaneUpdateEvent) -> (String, TranscriptMessage)? {
    switch update {
    case .v0(let value):
      return (
        value.paneId,
        TranscriptMessage(
          localId: value.localId, generation: value.generation, seq: value.seq,
          role: value.kind == .system_message ? .system : .assistant,
          kind: value.kind == .system_message ? .system : .message,
          text: value.text, complete: value.complete, subagentId: value.subagentId)
      )
    case .v1(let value):
      return (
        value.paneId,
        TranscriptMessage(
          localId: value.localId, generation: value.generation, seq: value.seq,
          role: .assistant, kind: .thought, text: value.text, complete: value.complete,
          subagentId: value.subagentId)
      )
    case .v2(let value):
      return toolEntry(
        value.paneId, value.localId, value.generation, value.seq, value.tool, value.subagentId)
    case .v3(let value):
      return toolEntry(
        value.paneId, value.localId, value.generation, value.seq, value.tool, value.subagentId)
    case .v4(let value):
      return (
        value.paneId,
        TranscriptMessage(
          localId: value.localId, generation: value.generation, seq: value.seq,
          role: .assistant, kind: .plan, text: "", complete: true, plan: value.entries,
          subagentId: value.subagentId)
      )
    case .v5(let value):
      return (
        value.paneId,
        TranscriptMessage(
          localId: value.localId, generation: value.generation, seq: value.seq,
          role: .assistant, kind: .usage, text: "", complete: true, usage: value.usage)
      )
    case .v6(let value):
      return (
        value.paneId,
        TranscriptMessage(
          localId: value.localId, generation: value.generation, seq: value.seq,
          role: .assistant, kind: .terminal, text: "", complete: false,
          terminal: TerminalOutput(
            terminalId: value.terminalId, bytes: value.bytes, offset: value.offset,
            truncated: value.truncated))
      )
    case .v7(let value):
      // The line is the engine's. Without it (an older engine) the transcript brings it.
      guard let text = value.text else { return nil }
      return (
        value.paneId,
        TranscriptMessage(
          localId: value.localId, generation: value.generation, seq: value.seq,
          role: .system, kind: .system, text: text, complete: true)
      )
    case .v8(let value):
      return (
        value.paneId,
        TranscriptMessage(
          localId: value.localId, generation: value.generation, seq: value.seq,
          role: .assistant, kind: .subagent, text: "",
          complete: value.subagent.status != .running, subagent: value.subagent,
          subagentId: value.subagentId)
      )
    }
  }

  /// The newest text of each reply that was streaming, written to the transcript.
  func applyPartialUpdates(_ batch: [AgentPartialUpdates.Update]) {
    for update in batch {
      agentPanes[update.paneId, default: AgentPaneView()].merge(update.message)
    }
  }

  /// A connection ends: the reply that was waiting for its frame is written before anything is
  /// dropped, and what the next connection must load again is forgotten.
  func resetAgentSession() {
    partials.flush()
    agentTranscriptRevisions.removeAll()
    agentTranscriptLoadsInFlight.removeAll()
  }

  func discardAgentPane(_ paneId: String) {
    partials.flush()
    agentPanes[paneId] = nil
    agentPanes.forget(paneId)
    messageFlows.forget(paneId)
    agentWebDrafts.removeValue(forKey: paneId)
  }

  private func loadHarnesses(rescan: Bool) async throws {
    harnessRefreshGeneration &+= 1
    let generation = harnessRefreshGeneration
    harnessLoadCount += 1
    defer { harnessLoadCount -= 1 }
    var cursor: String?
    var items: [HarnessInfo] = []
    var environmentIssue: HarnessEnvironmentIssue?
    repeat {
      let page = try await request(
        .harnessList,
        .encoded(
          HarnessListParams(
            cursor: cursor, limit: ClientPolicy.pageSizeHarnesses,
            rescan: cursor == nil ? rescan : nil)),
        timeoutSeconds: Self.catalogueTimeoutSeconds
      )
      .decoded(HarnessListResult.self)
      items.append(contentsOf: page.items)
      environmentIssue = environmentIssue ?? page.environmentIssue
      cursor = page.nextCursor
    } while cursor != nil
    if AgentCatalogResponseOrder.accepts(request: generation, latest: harnessRefreshGeneration) {
      harnesses = items
      harnessEnvironmentIssue = environmentIssue
    }
  }

  public func refreshHarnesses(rescan: Bool = false) {
    performBackground(.harnesses) { try await self.loadHarnesses(rescan: rescan) }
  }

  private func loadCustomHarnesses() async throws {
    customHarnesses = try await request(
      .harnessCustomList, .encoded(HarnessCustomListParams())
    ).decoded(HarnessCustomListResult.self).items
  }

  public func refreshCustomHarnesses() {
    performBackground(.customHarnesses) { try await self.loadCustomHarnesses() }
  }

  private func refreshAfterCustomHarnessMutation() async {
    do { try await loadCustomHarnesses() } catch {
      settleUnrequested(error, kind: "custom_harnesses_refresh", key: "custom")
    }
    do { try await loadHarnesses(rescan: true) } catch {
      settleUnrequested(error, kind: "harnesses_refresh", key: "harnesses")
    }
  }

  public func createCustomHarness(_ harness: HarnessLaunch) async throws -> HarnessLaunch {
    let result = try await mutation(
      .harnessCustomCreate,
      HarnessCustomCreateParams(harness: harness, idempotencyKey: UUID().uuidString)
    ).decoded(HarnessCustomMutationResult.self)
    await refreshAfterCustomHarnessMutation()
    return result.harness
  }

  public func updateCustomHarness(_ harness: HarnessLaunch) async throws -> HarnessLaunch {
    let result = try await mutation(
      .harnessCustomUpdate,
      HarnessCustomUpdateParams(harness: harness, idempotencyKey: UUID().uuidString)
    ).decoded(HarnessCustomMutationResult.self)
    await refreshAfterCustomHarnessMutation()
    return result.harness
  }

  public func removeCustomHarness(_ harnessId: String) async throws {
    _ = try await mutation(
      .harnessCustomRemove,
      HarnessCustomRemoveParams(harnessId: harnessId, idempotencyKey: UUID().uuidString)
    ).decoded(HarnessCustomRemoveResult.self)
    await refreshAfterCustomHarnessMutation()
  }

  public func refreshCatalogue(harness: String, paneId: String? = nil) {
    performBackground(.catalogue(harness: harness)) {
      self.modelRefreshGenerations[harness, default: 0] &+= 1
      let generation = self.modelRefreshGenerations[harness, default: 0]
      self.agentCatalogueLoadCounts[harness, default: 0] += 1
      defer {
        let remaining = self.agentCatalogueLoadCounts[harness, default: 1] - 1
        if remaining == 0 {
          self.agentCatalogueLoadCounts.removeValue(forKey: harness)
        } else {
          self.agentCatalogueLoadCounts[harness] = remaining
        }
      }
      var cursor: String?
      var models: [ModelInfo] = []
      var options: [ConfigOption] = []
      var source = ModelListSource.not_probed
      var pages = 0
      repeat {
        pages += 1
        let page = try await self.request(
          .modelList,
          .encoded(
            ModelListParams(
              harness: harness, paneId: paneId, cursor: cursor,
              limit: ClientPolicy.pageSizeModels)),
          timeoutSeconds: Self.catalogueTimeoutSeconds
        )
        .decoded(ModelListResult.self)
        models.append(contentsOf: page.items)
        options = page.options
        source = page.source
        cursor = page.nextCursor
      } while cursor != nil && pages < ClientPolicy.capsModelPages
      if AgentCatalogResponseOrder.accepts(
        request: generation, latest: self.modelRefreshGenerations[harness, default: 0]
      ) {
        self.agentCatalogues[harness] = AgentCatalogue(
          models: models, options: options, source: source)
      }
    }
  }

  /// `permissionMode` is one of the harness's own mode IDs; `nil` lets the
  /// engine apply the harness's preferred mode.
  public func createAgentPaneNow(
    directory: String, harness: String, model: String?, effort: String?,
    permissionMode: String? = nil, selectPane: Bool = true, workspaceId pinned: String? = nil
  ) async throws -> String {
    try await createPaneNow(
      directory: directory, workspaceId: pinned, selecting: selectPane
    ) { workspaceId, path in
      PaneCreateParams(
        workspaceId: workspaceId, mode: .agent, cwd: path,
        idempotencyKey: UUID().uuidString, harness: harness, model: model,
        effort: effort, permissionMode: permissionMode,
        acknowledgedPackage: HarnessPickerModel.acknowledgedPackage(for: self.harness(id: harness)))
    }
  }

  func composerAttachments(for paneId: String) -> AgentComposerAttachments {
    drafts.attachments(for: paneId, linkHostFiles: sharesHostFiles) { [weak self] in
      let images = self?.agentWebDrafts[paneId]?.images ?? []
      return (images.count, images.reduce(0) { $0 + $1.bytes.count })
    }
  }

  public func attachWebElements(
    from sourcePaneId: String, package: WebElementPackage,
    images: [WebHostAttachment], to agentPaneId: String
  ) throws(WebElementAttachFailure) {
    guard package.elements.count == images.count, !package.elements.isEmpty else {
      throw .invalidSelection
    }
    let staged = composerAttachments(for: agentPaneId)
    guard package.elements.count + staged.items.count <= ProtocolLimits.promptAttachments else {
      throw .tooMany
    }
    guard panes.contains(where: { $0.paneId == agentPaneId && $0.mode == .agent }) else {
      throw .missingAgent
    }
    let imageBytes = images.reduce(0) { $0 + $1.bytes.count }
    let limit =
      (ProtocolLimits.acpMessageBytes - ProtocolLimits.promptBytes * 2 - 32_768) * 3 / 4
    let total = staged.items.reduce(imageBytes) { $0 + $1.uploadedBytes }
    guard imageBytes <= limit, total <= ProtocolLimits.promptAttachmentTotalBytes else {
      throw .tooLarge
    }
    agentWebDrafts[agentPaneId] = AgentWebAttachmentDraft(
      sourcePaneId: sourcePaneId, package: package, images: images)
    select(agentPaneId)
  }

  public func discardWebAttachmentDraft(_ paneId: String) {
    agentWebDrafts.removeValue(forKey: paneId)
  }

  public func cancelAgent(_ paneId: String) {
    perform {
      _ = try await self.mutation(
        .paneCancel, PaneCancelParams(paneId: paneId, idempotencyKey: UUID().uuidString))
    }
  }

  public func answerPermission(_ request: PermissionRequest, optionId: String) {
    answerPermission(request, optionId: optionId, onFailure: {})
  }

  func answerPermission(
    _ request: PermissionRequest, optionId: String, onFailure: @escaping @MainActor () -> Void
  ) {
    perform {
      do {
        try await self.answerPermission(
          paneId: request.paneId, requestId: request.requestId, optionId: optionId)
      } catch {
        onFailure()
        throw error
      }
    }
  }

  public func answerElicitation(_ request: ElicitationRequest, fields: JsonValue?, cancel: Bool) {
    answerElicitation(request, fields: fields, cancel: cancel, onFailure: {})
  }

  func answerElicitation(
    _ request: ElicitationRequest, fields: JsonValue?, cancel: Bool,
    onFailure: @escaping @MainActor () -> Void
  ) {
    perform {
      do {
        _ = try await self.mutation(
          .paneElicitationAnswer,
          PaneElicitationAnswerParams(
            paneId: request.paneId, requestId: request.requestId, fields: fields,
            cancel: cancel, idempotencyKey: UUID().uuidString))
      } catch {
        onFailure()
        throw error
      }
    }
  }

  public func setAgentConfig(_ paneId: String, configId: String, value: ConfigValue) {
    // The engine takes no change while a switch runs, from a menu or from the keyboard.
    guard !HarnessSwitchModel.isSwitching(agentPanes[paneId]?.harnessSwitch) else { return }
    perform {
      _ = try await self.mutation(
        .paneConfigSet,
        PaneConfigSetParams(
          paneId: paneId, configId: configId, value: value,
          idempotencyKey: UUID().uuidString),
        timeoutSeconds: engineDeadlineTimeout(ProtocolLimits.noSignalSec))
    }
  }

  public func switchAgentHarness(
    _ paneId: String, harness: String, model: String? = nil, effort: String? = nil
  ) async throws -> PaneHarnessSwitchResult {
    let result = try await mutation(
      .paneHarnessSwitch,
      PaneHarnessSwitchParams(
        paneId: paneId, harness: harness, model: model, effort: effort,
        acknowledgedPackage: HarnessPickerModel.acknowledgedPackage(for: self.harness(id: harness)),
        idempotencyKey: UUID().uuidString),
      timeoutSeconds: engineDeadlineTimeout(ProtocolLimits.harnessSwitchTimeoutSec)
    ).decoded(PaneHarnessSwitchResult.self)
    do {
      try await loadAgentPane(paneId, replacing: false)
    } catch {
      settleUnrequested(error, kind: "switch_transcript", key: paneId, rereading: paneId)
    }
    return result
  }

  public func removeQueuedPrompt(_ paneId: String, promptId: String) {
    let prompt = agentPanes[paneId]?.queue.first { $0.promptId == promptId }
    let sent = drafts.sentFiles(with: promptId, in: paneId)
    perform {
      guard try await self.takeOutQueuedPrompt(paneId, promptId: promptId) else { return }
      // Another agent's message is not the person's to edit.
      guard let prompt, prompt.agentMessage == nil, self.agentPanes[paneId] != nil else { return }
      self.drafts.takeBack(prompt.text, with: sent, for: paneId, client: self)
    }
  }

  @discardableResult
  func takeOutQueuedPrompt(_ paneId: String, promptId: String) async throws -> Bool {
    let result = try await mutation(
      .paneQueueRemove,
      PaneQueueRemoveParams(
        paneId: paneId, promptId: promptId, idempotencyKey: UUID().uuidString))
    return result["removed"] == .bool(true)
  }

  public func resumeAgentQueue(_ paneId: String) {
    perform {
      _ = try await self.mutation(
        .paneQueueResume,
        PaneQueueResumeParams(paneId: paneId, idempotencyKey: UUID().uuidString))
    }
  }
}
