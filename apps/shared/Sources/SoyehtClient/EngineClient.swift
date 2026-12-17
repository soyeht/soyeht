import Foundation
import Observation
import SoyehtProtocol

@MainActor @Observable
public final class EngineClient {
  /// Every pane. Reading the list follows every change of every pane; a view that shows one pane
  /// reads `pane(_:)`, one that shows a workspace `panes(in:)` (see `PaneStore`).
  public internal(set) var panes: [Pane] {
    get { paneStore.all }
    set { paneStore.replaceAll(newValue) }
  }
  let paneStore = PaneStore()
  @ObservationIgnored lazy var attentionTracker = AgentAttentionTracker { [unowned self] in
    AgentAttentionPolicy.summarize(
      panes: self.paneStore.allUntracked, attention: { self.agentPanes.attention(for: $0) },
      unseen: { self.agentPanes.unseenOutcome(of: $0) })
  }
  public private(set) var workspaces: [Workspace] = []
  public internal(set) var devices: [Device] = []
  public internal(set) var pairRequests: [PairPrompt] = []
  /// Each agent pane is observed on its own (`AgentPaneStore`): a chunk for one pane redraws that
  /// pane's views and no other.
  public let agentPanes = AgentPaneStore()
  public internal(set) var agentWebDrafts: [String: AgentWebAttachmentDraft] = [:]
  public internal(set) var harnesses: [HarnessInfo] = []
  public internal(set) var harnessLoadCount = 0
  /// What the engine last said this machine has of what the app needs; `nil` until it does.
  public internal(set) var readiness: EngineReadinessResult?
  public internal(set) var customHarnesses: [HarnessLaunch] = []
  public internal(set) var harnessEnvironmentIssue: HarnessEnvironmentIssue?
  public internal(set) var preferredHarnessId: String?
  /// Default permission mode of new panes per harness; a key means asked (`nil`: no preference).
  public internal(set) var harnessDefaultModes: [String: String?] = [:]
  public internal(set) var agentCatalogues: [String: AgentCatalogue] = [:]
  public internal(set) var agentCatalogueLoadCounts: [String: Int] = [:]
  public internal(set) var tasks: [TaskRecord] = []
  public internal(set) var taskDetails: [String: TaskShowResult] = [:]
  public internal(set) var attentionByWorkspace: [String: [AttentionItem]] = [:]
  public internal(set) var paneLoops: [String: LoopConfig] = [:]
  /// The usage readings of the providers; the client asks the engine, the replica keeps them.
  public let usage = UsageReplica()
  /// The trust of each open workspace's folder; the client asks the engine, the replica keeps it.
  public let projectTrust = ProjectTrustReplica()
  /// The avatars: the library and the avatar each workspace has (contract 19).
  public let avatars = AvatarReplica()
  /// What making a face needs on the engine: the image providers and the face models.
  public let avatarFace = AvatarFaceReplica()
  /// The conversations with the avatars, one per avatar pane.
  public let avatarPanes = AvatarPanes()
  /// The packages of the avatars this device keeps and relays.
  public let avatarPackages = AvatarPackageLibrary()
  public internal(set) var slashSources = SlashSources()
  public internal(set) var editorFiles: [String: EditorFileView] = [:]
  public internal(set) var editorNavigationTarget: EditorNavigationTarget?
  public internal(set) var editorWorkspace = EditorWorkspaceReplica()
  public internal(set) var writingDocuments: [String: WritingDocumentView] = [:]
  public internal(set) var webPanes: [String: WebPaneView] = [:]
  public internal(set) var localServers: [LocalServer] = []
  public internal(set) var connected = false
  public internal(set) var connectionRevision: UInt64 = 0
  /// Per agent pane, how many times the engine loaded its session again: it replays the stored
  /// transcript with ids of its own, so what a follower reads then is not news.
  var agentSessionStarts: [String: UInt64] = [:]

  /// What changes each time an agent pane is read again for a reason of its own.
  func agentReadEpoch(of paneId: String) -> AvatarReadEpoch {
    AvatarReadEpoch(connection: connectionRevision, replays: agentSessionStarts[paneId] ?? 0)
  }
  /// The kind of the refusal that made the saved access no good, when it did (`credentialRejected`).
  public internal(set) var credentialRejection: String?
  /// Why the route stopped and waits for the person ("Try again", or confirming a changed engine);
  /// `nil` while it is connected, connecting, or dialled again by a timer.
  public internal(set) var routeProblem: ClientFailure?
  public internal(set) var connectionText = ActiveProfile.values.connectingText
  public var problem: String?
  /// How many failures of loads nobody asked for were only logged (`settleUnrequested`).
  @ObservationIgnored var quietFailures = 0
  /// The reads of a pane that wait for one another (`refresh(onPane:coalescing:)`).
  @ObservationIgnored let readFlights = ReadFlights()
  var backgroundLoads: [BackgroundLoad: BackgroundLoadRecord] = [:]
  public internal(set) var selectedPaneId: String?
  @ObservationIgnored lazy var terminalPresenters = TerminalPresenters(control: self)
  @ObservationIgnored public lazy var paneLayouts = PaneLayoutController {
    [weak self] workspaceId, state in
    guard let self else { throw ClientFailure.disconnected }
    let workspace = try await self.setWorkspacePaneLayout(workspaceId: workspaceId, state: state)
    return PaneLayoutState(
      workspaceLayout: workspace.layout,
      livePanes: self.layoutPanes(self.panes.filter { $0.workspaceId == workspaceId }))
  }
  public internal(set) var pairCode: DevicePairStartResult?
  /// Whether paired devices can reach the engine; `nil` until the engine says.
  public internal(set) var reachability: EngineReachability?
  public internal(set) var connectionActor: Actor?
  /// The name the engine's machine gave itself in `welcome`, as it may be shown; `nil` when it
  /// sent none (the route then names the machine).
  public internal(set) var machineName: String?
  /// What is known of the machine this client shows, when it is not this computer's own.
  public internal(set) var remote = RemoteMachineState()
  /// The unsent prompts and staged files of this engine's panes (an id belongs to its machine).
  public internal(set) var drafts: AgentPromptDrafts = .shared
  public internal(set) var engineCapabilities: Set<String> = []
  @ObservationIgnored private let terminalSinks = TerminalOutputSinks()
  #if os(macOS)
    @ObservationIgnored let terminalViewRegistry = MacTerminalViewRegistry()
  #endif
  public internal(set) var terminalOutput: ((Data, Bool) -> Void)? {
    get { terminalSinks.selected }
    set { terminalSinks.selected = newValue }
  }
  /// The wire and the requests waiting on it, used off the main actor too.
  @ObservationIgnored let channel = RequestChannel()
  var wire: Wire? { channel.wire }
  #if DEBUG
    @ObservationIgnored var requestStub: RequestStub?
  #endif
  @ObservationIgnored var lifecycle: Task<Void, Never>?
  private var pending: PendingRequests { channel.pending }
  @ObservationIgnored private var snapshot = SnapshotAssembly()
  /// Not observed: positions move with every chunk. A view reads `terminalGapTexts`.
  @ObservationIgnored var terminalStreams = TerminalStreamReplica() { didSet { syncGapTexts() } }
  var terminalGapTexts: [String: String] = [:]
  @ObservationIgnored private var terminalSubscriptionsInFlight: Set<String> = []
  /// One terminal replay at a time on the connection (`TerminalReplayGate`).
  @ObservationIgnored var replayGate = TerminalReplayGate()
  /// Terminals whose output reached no surface, so the surface that claims the pane next starts
  /// without it and must ask for the screen again.
  @ObservationIgnored private var terminalsWithDroppedOutput: Set<String> = []
  @ObservationIgnored private var cursor: UInt64 = 0
  /// Unapplied output a connection may hold before it ends (a test lowers it).
  @ObservationIgnored var incomingQueueBytes = ClientPolicy.capsIncomingQueueBytes
  /// Terminal input leaves from its own task, never behind the main actor.
  @ObservationIgnored private lazy var terminalInput = TerminalInputQueue.sending(
    through: channel, isConnected: { [weak self] in await self?.connected == true },
    failed: { [weak self] in
      let text = $0.localizedDescription
      Task { @MainActor in self?.problem = text }
    })
  @ObservationIgnored private var resizeTasks: [String: Task<Void, Never>] = [:]
  @ObservationIgnored private var resizeGenerations: [String: UInt64] = [:]
  @ObservationIgnored private var webHostTasks: [String: Task<Void, Never>] = [:]
  @ObservationIgnored var responseAttachments = ResponseAttachmentAssembly()
  /// Panes the engine closed since the last snapshot; a late event about one never brings it back.
  @ObservationIgnored var closedPaneIds: Set<String> = []
  @ObservationIgnored private var lastAgentPaneByWorkspace: [String: String] = [:]
  @ObservationIgnored var agentTranscriptRevisions: [String: UInt64] = [:]
  @ObservationIgnored lazy var partials = AgentPartialFlusher(self)
  @ObservationIgnored var agentTranscriptLoadsInFlight: [String: UInt64] = [:]
  @ObservationIgnored var harnessRefreshGeneration: UInt64 = 0
  @ObservationIgnored var modelRefreshGenerations: [String: UInt64] = [:]
  @ObservationIgnored var editorWriteQueues: [String: [[TextEdit]]] = [:]
  @ObservationIgnored var editorWriteTasks: [String: Task<Void, Never>] = [:]
  @ObservationIgnored var editorRefreshTasks: [String: Task<Void, Never>] = [:]
  @ObservationIgnored var editorRefreshGeneration: [String: UInt64] = [:]
  @ObservationIgnored var writingRefreshTasks: [String: Task<Void, Never>] = [:]
  @ObservationIgnored var writingRefreshGeneration: [String: UInt64] = [:]
  @ObservationIgnored let socket: String
  @ObservationIgnored let credential: DeviceCredential?
  @ObservationIgnored let webHost: (any WebHostPort)?
  @ObservationIgnored var webHostRefused = false
  /// How a remote machine is reached by `ssh`, when it is.
  @ObservationIgnored let bridge: SSHBridge?
  /// Decides whether the engine id this connection claims may be used (`EngineGate`).
  @ObservationIgnored public var identityGate: EngineGate?
  /// The system woke while the route was waiting to be dialled (`systemWoke`).
  @ObservationIgnored var wakeRequested = false
  /// True for a paired iPhone or iPad. A paired device is a full remote control of the Mac;
  /// this only selects its transport, handshake and background behavior, never fewer powers.
  public var pairedDevice: Bool { credential != nil }
  /// Stable namespace for device-local presentation state. It is not a credential or token.
  public var engineId: String? { credential?.engineId }

  public init(socket: String = ActiveProfile.socketPath, webHost: (any WebHostPort)? = nil) {
    self.socket = socket
    credential = nil
    bridge = nil
    self.webHost = webHost
    watchAttention()
  }
  public init(credential: DeviceCredential) {
    self.credential = credential
    socket = ""
    bridge = nil
    webHost = nil
    watchAttention()
  }
  /// A remote machine reached through `ssh` (`init(ssh:launcher:)`): no web host, ever.
  init(bridge: SSHBridge) {
    self.bridge = bridge
    socket = ""
    credential = nil
    webHost = nil
    watchAttention()
  }
  public func start() {
    // A route that stopped for a reason of its own waits for the person's "Try again" and nothing
    // else dials it (contract 22, section 4.5).
    guard lifecycle == nil, routeProblem == nil else { return }
    lifecycle = Task { [weak self] in
      var backoff = ReconnectBackoff()
      while !Task.isCancelled {
        guard let self else { return }
        var stopped = false
        do {
          try await self.session()
          backoff.reset()
        } catch {
          let error = self.routeFailure(error)
          self.connectionText = error.localizedDescription
          if case ClientFailure.remote(let kind, _, _) = error {
            // Another Mac app already hosts the browser: connect without claiming it.
            if kind == ErrorKind.web_host_unavailable.rawValue { self.webHostRefused = true }
            if self.pairedDevice
              && ClientFailure.refusesCredential(kind: kind)
            {
              self.credentialRejection = kind
              self.disconnect()
              return
            }
          }
          stopped = self.stopsRetrying(after: error)
        }
        if Task.isCancelled { break }
        self.disconnect()
        if stopped { return }
        do {
          if try await self.rest(for: backoff.next()) { _ = backoff.wake() }
        } catch { break }
      }
    }
  }
  public func stop() {
    avatarPackages.stop()
    lifecycle?.cancel()
    lifecycle = nil
    disconnect()
  }
  func disconnect() {
    (connected, engineCapabilities) = (false, [])
    resetAgentSession()
    for task in editorWriteTasks.values { task.cancel() }
    editorWriteTasks.removeAll()
    editorWriteQueues.removeAll()
    for task in editorRefreshTasks.values { task.cancel() }
    editorRefreshTasks.removeAll()
    editorRefreshGeneration.removeAll()
    for task in writingRefreshTasks.values { task.cancel() }
    writingRefreshTasks.removeAll()
    writingRefreshGeneration.removeAll()
    for replica in replicas { replica.cancelInFlight() }
    for task in webHostTasks.values { task.cancel() }
    webHostTasks.removeAll()
    for task in resizeTasks.values { task.cancel() }
    resizeTasks.removeAll()
    resizeGenerations.removeAll()
    terminalSubscriptionsInFlight.removeAll()
    terminalsWithDroppedOutput.removeAll()
    replayGate.reset()
    // A machine out of reach keeps its last-known workspaces; the phone's Mac does not (section 2).
    if pairedDevice && !remote.isRemote {
      panes = []
      workspaces = []
      paneLayouts.removeAll()
      agentPanes.removeAll()
      agentWebDrafts = [:]
      tasks = []
      taskDetails = [:]
      attentionByWorkspace = [:]
      paneLoops = [:]
      for replica in replicas { replica.reset() }
      editorFiles = [:]
      writingDocuments = [:]
      webPanes = [:]
      localServers = []
      terminalOutput?(Data(), true)
    }
    connectionActor = nil
    terminalStreams.removeAll()
    responseAttachments.reset()
    channel.closeDialling()
    wire?.close()
    channel.attach(nil)
    pending.failAll(ClientFailure.disconnected)
    snapshot = SnapshotAssembly()
  }
  private func session() async throws {
    wakeRequested = false
    let wire = makeWire()
    channel.dial(wire)
    // The wire ends with this session, attached or not: no `ssh` is left running (section 4.5).
    defer { channel.close(dialled: wire) }
    try Task.checkCancellation()
    try await wire.open()
    let challenge = try await wire.next()
    guard challenge.kind == 1 else { throw ClientFailure.invalidFrame }
    let first = try JSONDecoder().decode(JsonValue.self, from: challenge.payload)
    guard first["method"].eventName == .authChallenge else { throw ClientFailure.invalidFrame }
    // What the engine says it is is a claim, and the owner of this client may refuse it before
    // anything is sent (a paired engine proves it in `welcome`).
    if credential == nil, identityGate != nil { try admit(claim: first["params"]) }
    // Nothing a caller asks reaches the engine before that verdict: the channel writes to the wire
    // only once it is attached here.
    try Task.checkCancellation()
    channel.attach(wire)
    channel.endDial(of: wire)
    // The reader runs on no actor; this actor applies what it queues (ADR 0173).
    let queue = IncomingQueue(limitBytes: incomingQueueBytes)
    let pending = pending
    let reader = Task.detached {
      await EngineReader.run(wire: wire, pending: pending, queue: queue)
    }
    let applier = Task { [weak self] in await self?.apply(queue, from: wire) }
    defer {
      reader.cancel()
      wire.close()
      queue.finish()
    }
    let (hello, verification): (HelloParams, EngineVerification?) =
      try credential.map {
        try $0.hello(challenge: first["params"].decoded(AuthChallengeEvent.self))
      } ?? (helloParams, nil)
    let welcome = try await request(.hello, .encoded(hello), lane: .priority).decoded(Welcome.self)
    try verification?.check(welcome)
    if let credential { try admit(engineId: credential.engineId) }
    try ProtocolVersion.require(welcome.protocolVersion)
    guard welcome.role == (pairedDevice ? .human_device : .human_local) else {
      throw ClientFailure.invalidFrame
    }
    recordWelcome(welcome, client: hello.client, deviceId: credential?.deviceId)
    // The session's own requests go in the priority lane: a line full of loads nobody asked for
    // must not fail the connection (ADR 0173).
    _ = try await request(.stateSnapshot, .object([:]), lane: .priority)
    try await loadPreferredHarness()
    _ = try await request(
      .eventsSubscribe, .object(["since": .string(String(cursor))]), lane: .priority)
    try await loadUsage()
    try await avatars.load(from: self)
    await avatarFace.load(from: self)
    avatarPanes.settle(in: self)
    avatarPackages.settle(in: self, listed: true)
    if route == .local { try await loadLocalServers() }
    try await settleConnection()
    if remote.isRemote { await checkLogoutBehaviour() }
    await applier.value
  }
  func request(
    _ method: RequestMethod, _ params: JsonValue, timeoutSeconds: Double = defaultRequestTimeout,
    lane: RequestLane = .normal, attachments: [WebHostAttachment] = []
  ) async throws -> JsonValue {
    try await requestResponse(
      method, params, timeoutSeconds: timeoutSeconds, lane: lane, attachments: attachments
    ).value
  }
  func requestResponse(
    _ method: RequestMethod, _ params: JsonValue, timeoutSeconds: Double = defaultRequestTimeout,
    lane requested: RequestLane = .normal, attachments: [WebHostAttachment] = []
  ) async throws -> EngineResponse {
    try await refusalsShown(of: method) {
      if let stubbed = try await stubbedResponse(method, params) { return stubbed }
      // A request given longer than the usual wait can hold its place for long: it is not counted.
      let lane: RequestLane = timeoutSeconds > defaultRequestTimeout ? .priority : requested
      return try await channel.response(
        method, params, timeoutSeconds: timeoutSeconds, lane: lane, attachments: attachments)
    }
  }
  func pendingResponse(
    _ method: RequestMethod, _ params: JsonValue, timeoutSeconds: Double,
    waitForTimeout: @escaping @Sendable (RequestMethod, Double) async throws -> Void,
    send: @escaping @Sendable (String) async throws -> Void
  ) async throws -> EngineResponse {
    let pending = pending
    return try await pending.response(
      method, params, timeoutSeconds: timeoutSeconds, waitForTimeout: waitForTimeout,
      onTimeout: { [channel] in channel.wire?.close() },
      start: { id in
        Task {
          do { try await send(id) } catch { pending.fail(id, error) }
        }
      })
  }
  /// Retry only connection loss, with the same mutation parameters and idempotency key.
  func mutation<T: Encodable>(
    _ method: RequestMethod, _ params: T, timeoutSeconds: Double = defaultRequestTimeout,
    attachments: [WebHostAttachment] = []
  ) async throws -> JsonValue {
    let value = try JsonValue.encoded(params)
    for attempt in 0..<3 {
      do {
        return try await request(
          method, value, timeoutSeconds: timeoutSeconds, attachments: attachments)
      } catch let error
        as ClientFailure
        where error.canRetry && attempt < 2
      {
        for _ in 0..<120 {
          if connected { break }
          try await Task.sleep(for: .milliseconds(100))
        }
      }
    }
    throw ClientFailure.disconnected
  }
  private func acceptWebHostRequest(_ message: JsonValue) throws -> Bool {
    guard let method = message["method"].string, let id = message["id"].string else {
      return false
    }
    guard method == RequestMethod.webCommand.rawValue, webHostTasks[id] == nil else {
      throw ClientFailure.invalidFrame
    }
    // A remote engine is shown, not obeyed: nothing is drawn on its word (contract 22, section 7).
    guard route == .local else {
      let activeWire = wire
      Task { [refusal = WebHostResponder.refusalOnRemote(id: id)] in
        do { try await activeWire?.send(refusal) } catch { activeWire?.close() }
      }
      return true
    }
    let command = try message["params"].decoded(WebCommandParams.self)
    guard webHostTasks.count < ProtocolLimits.webCommandWaiters else {
      throw ClientFailure.invalidFrame
    }
    let activeWire = wire
    let host = webHost
    webHostTasks[id] = Task { [weak self] in
      let response = await WebHostResponder.response(id: id, command: command, host: host)
      guard let self, self.wire === activeWire else { return }
      do { try await activeWire?.send(response) } catch { activeWire?.close() }
      self.webHostTasks.removeValue(forKey: id)
    }
    return true
  }
  func receive(message: JsonValue) throws {
    guard message["jsonrpc"].string == "2.0" else { throw ClientFailure.invalidFrame }
    if try acceptWebHostRequest(message) { return }
    if message["id"] == .null, message["error"] != .null {
      throw ClientFailure.remote(
        message["error"]["data"]["kind"].string ?? ErrorKind.internal_error.rawValue,
        message["error"]["message"].string ?? "Connection closed",
        retryAfterSec: message["error"]["data"]["retryAfterSec"].int.flatMap(UInt32.init))
    }
    guard let method = message["method"].string else { return }
    let params = message["params"]
    if let text = params["eventId"].string {
      guard let next = UInt64(text) else { throw ClientFailure.invalidFrame }
      if next <= cursor { return }
      cursor = next
    }
    guard let eventName = EventName(rawValue: method) else { return }
    switch eventName {
    case .stateSnapshotPart: try snapshot.append(params.decoded(StateSnapshotPartEvent.self))
    case .paneCreated, .paneUpdated, .paneRenamed, .paneClosed, .paneStateChanged:
      try applyPaneEvent(eventName, params)
    case .workspaceCreated, .workspaceRenamed, .workspaceLayoutUpdated:
      let workspace = try params["workspace"].decoded(Workspace.self)
      upsertWorkspace(workspace)
      synchronizePaneLayout(workspace)
    case .workspaceClosed: applyWorkspaceClosed(params)
    case .streamReplayStart:
      if let replay = try terminalStreams.start(params.decoded(StreamReplayStartEvent.self)) {
        replayGate.progress(replay.paneId)
        if replay.reset { deliverTerminalOutput(to: replay.paneId, bytes: Data(), reset: true) }
      }
    case .streamGap:
      if let paneId = try terminalStreams.gap(params.decoded(StreamGapEvent.self)) {
        replayGate.progress(paneId)
      }
    case .streamReplayDone:
      if let paneId = try terminalStreams.finish(params.decoded(StreamReplayDoneEvent.self)) {
        replayGate.replayEnded(paneId)
      }
    case .devicePairRequested, .devicePaired, .deviceRevoked:
      try applyDeviceEvent(eventName, params)
    case .paneUpdate, .panePermissionRequested, .panePermissionAnswered,
      .paneElicitationRequested, .paneElicitationAnswered, .paneQueued,
      .paneQueuePaused, .paneQueueResumed, .paneSessionStarted, .paneTurnEnded,
      .paneSessionLost, .paneNeedsLogin, .paneAuthFinished, .paneConfigFailed,
      .paneHarnessSwitchStarted, .paneHarnessSwitchDone, .paneHarnessSwitchFailed:
      try applyAgentEvent(eventName, params)
    case .taskCreated, .taskMoved, .taskClaimed, .taskReleased, .taskCommented,
      .taskSubitemChanged, .taskBlocked, .taskUnblocked, .taskPhraseChanged,
      .taskUpdated, .taskAttention:
      try applyTaskEvent(eventName, params)
    case .attentionChanged: try applyAttentionEvent(params)
    case .loopTick, .loopStopped: try applyLoopEvent(eventName, params)
    case .usageChanged, .projectTrustChanged: try applyReplicaEvent(eventName, params)
    case .skillsChanged, .paneCommandsChanged: try applySlashEvent(eventName, params)
    case .fileChangedOnDisk, .fileSaved, .fileSaveFailed, .fileConflict, .lspDiagnostics,
      .editorAgentCursor, .editorReviewRequested, .editorTabsUpdated, .projectEntryRenamed,
      .projectTreeChanged:
      try applyEditorEvent(eventName, params)
    case .serversLocalChanged, .webNavigated, .webConsoleCounts, .webAgentDriving:
      try applyWebEvent(eventName, params)
    case .settingsChanged: try applySettingsChanged(params.decoded(SettingsChangedEvent.self))
    case .engineReachabilityChanged: try applyReachability(params)
    case .avatarChanged:
      let event = try params.decoded(AvatarChangedEvent.self)
      avatars.apply(event)
      if event.removed == true { avatarPackages.forget(event.avatarId) }
      avatarPanes.settle(in: self)
      avatarPackages.settle(in: self, listed: false)
    case .avatarBuildProgress: try avatars.applyProgress(params)
    case .avatarModelsChanged: try avatarFace.applyStatus(params)
    case .avatarModelsProgress: try avatarFace.applyProgress(params)
    case .authChallenge, .pairResult, .devicePairTailnetChanged, .engineUpdating, .engineRestarted,
      .ptydReconnected, .ptydLost, .paneConfigChanging, .paneConfigChanged,
      // The carrier of a move (contract 26) reads these; nothing draws them before it exists.
      .moveUpdated, .moveProgress:
      break
    case .writingChanged: try applyWritingEvent(params)
    }
  }
  func applyWorkspaceClosed(_ params: JsonValue) {
    let workspaceId = params["workspaceId"].string
    workspaces.removeAll { $0.workspaceId == workspaceId }
    forgetWorkspace(workspaceId)
  }
  func applyPaneEvent(_ eventName: EventName, _ params: JsonValue) throws {
    switch eventName {
    case .paneCreated:
      try applyPaneCreated(params.decoded(PaneCreatedEvent.self))
    case .paneUpdated, .paneRenamed:
      let pane = try params["pane"].decoded(Pane.self)
      acceptPane(pane)
    case .paneClosed: removePane(params["paneId"].string)
    case .paneStateChanged:
      let event = try params.decoded(PaneStateChangedEvent.self)
      if let pane = pane(event.paneId) {
        // The engine sends the pane and then its state: a state the pane holds already is not a
        // change for any view.
        if pane.state != event.state || pane.source != event.source
          || pane.confidence != event.confidence || pane.phrase != event.phrase
        {
          paneStore.update(event.paneId) {
            $0.state = event.state
            $0.source = event.source
            $0.confidence = event.confidence
            $0.phrase = event.phrase
          }
        }
        if pane.mode == .agent && event.state == .dead { refreshHarnesses() }
      }
    default: break
    }
  }

  func acceptPane(_ pane: Pane) {
    guard upsertPane(pane) else { return }
    #if os(macOS)
      if pane.mode == .terminal, connected, !terminalStreams.contains(pane.paneId) {
        refresh(onPane: pane.paneId) { try await self.subscribe(pane.paneId) }
      }
    #endif
    if pane.mode == .agent {
      agentPanes.noteSession(of: pane)
      avatarPanes.settle(in: self)
    }
    upsertWebPane(pane)
  }

  func upsertWorkspace(_ workspace: Workspace) {
    if let index = workspaces.firstIndex(where: { $0.workspaceId == workspace.workspaceId }) {
      workspaces[index] = workspace
    } else {
      workspaces.append(workspace)
    }
  }
  func applySnapshot(_ value: JsonValue) throws {
    let result = try value.decoded(StateSnapshotResult.self)
    let sections = try snapshot.finish(result)
    let panes = try (sections["panes"] ?? []).map { try $0.decoded(Pane.self) }
    let workspaces = try (sections["workspaces"] ?? []).map { try $0.decoded(Workspace.self) }
    let requests = try (sections["requests"] ?? []).filter { $0["kind"].string == "device_pair" }
      .map { try PairPrompt($0.decoded(DevicePairPending.self)) }
    self.devices = try (sections["devices"] ?? []).map { try $0.decoded(Device.self) }.filter {
      !$0.revoked
    }
    self.panes = panes
    closedPaneIds.removeAll()
    let terminalPaneIds = Set(panes.lazy.filter { $0.mode == .terminal }.map(\.paneId))
    terminalStreams.retainOnly(terminalPaneIds)
    terminalSinks.retainOnly(terminalPaneIds)
    terminalsWithDroppedOutput.formIntersection(terminalPaneIds)
    for paneId in resizeTasks.keys.filter({ !terminalPaneIds.contains($0) }) {
      resizeTasks.removeValue(forKey: paneId)?.cancel()
      resizeGenerations.removeValue(forKey: paneId)
    }
    #if os(macOS)
      terminalViewRegistry.retainOnly(terminalPaneIds)
    #endif
    self.workspaces = workspaces
    paneLayouts.retainOnly(workspaceIds: Set(workspaces.map(\.workspaceId)))
    for workspace in workspaces { synchronizePaneLayout(workspace) }
    try applyAgentSnapshot(sections, panes: panes)
    try applyTaskSnapshot(sections, panes: panes)
    try applyEditorSnapshot(sections, panes: panes)
    try applyWritingSnapshot(sections, panes: panes)
    try applyProjectTrustSnapshot(sections)
    applyWebSnapshot(panes: panes)
    pairRequests = requests
    cursor = UInt64(result.cursor)!
    if !panes.contains(where: { $0.paneId == selectedPaneId }) {
      selectedPaneId = result.focus?.paneId ?? panes.first?.paneId
    }
    snapshot = SnapshotAssembly()
  }
  public func select(_ paneId: String?) {
    guard selectedPaneId != paneId else { return }
    let old = selectedPaneId
    selectedPaneId = paneId
    if let pane = panes.first(where: { $0.paneId == paneId }), pane.mode == .agent {
      lastAgentPaneByWorkspace[pane.workspaceId] = pane.paneId
    }
    #if !os(macOS)
      terminalOutput?(Data(), true)
    #endif
    guard connected else { return }
    perform {
      #if !os(macOS)
        if let old { try await self.unsubscribeAfterSelecting(from: old) }
      #endif
      if let paneId, self.selectedPaneId == paneId {
        guard try await self.focusEnginePane(paneId) else { return }
        if self.selectedPaneId == paneId,
          let pane = self.panes.first(where: { $0.paneId == paneId })
        {
          switch pane.mode {
          case .terminal:
            if !self.terminalStreams.contains(paneId) { try await self.subscribe(paneId) }
          case .agent:
            await self.hydratePresentedAgentPanes([
              PresentedPane(paneId: paneId, isVisible: true)
            ])
          case .editor: await self.loadEditorPane(paneId)
          case .web: break
          case .writing: try await self.loadWritingPane(paneId)
          }
        }
      }
    }
  }

  public func preferredAgentPane(in workspaceId: String) -> Pane? {
    if let paneId = lastAgentPaneByWorkspace[workspaceId],
      let pane = panes.first(where: { $0.paneId == paneId && $0.mode == .agent })
    {
      return pane
    }
    return panes.first { $0.workspaceId == workspaceId && $0.mode == .agent }
  }
  func subscribe(_ pane: String) async throws {
    guard !terminalSubscriptionsInFlight.contains(pane) else { return }
    terminalSubscriptionsInFlight.insert(pane)
    defer { terminalSubscriptionsInFlight.remove(pane) }
    // The tail is queued by the engine for this connection, up to `ProtocolLimits.tailBytes`;
    // the next subscribe waits until this one's replay has been read.
    guard let turn = await replayGate.enter() else { throw ClientFailure.disconnected }
    defer { replayGate.leave(turn) }
    // The pane may have closed or changed while this subscribe waited for its turn.
    guard isTerminal(pane) else { return }
    terminalsWithDroppedOutput.remove(pane)
    replayGate.expectReplay(of: pane)
    // One subscribe at a time (`replayGate`), and the stream is what the screen shows: it does
    // not wait in the line of loads.
    _ = try await request(
      .paneStreamSubscribe, .object(["paneId": .string(pane), "from": .string("tail")]),
      lane: .priority)
    if terminalStreams.contains(pane) { await replayGate.awaitReplayEnd(of: pane, turn: turn) }
  }
  public func refreshTerminal() {
    guard let pane = selectedPaneId, selectedPane?.mode == .terminal, connected else { return }
    perform { try await self.subscribe(pane) }
  }
  public func refreshTerminal(_ paneId: String) {
    guard connected, panes.contains(where: { $0.paneId == paneId && $0.mode == .terminal })
    else { return }
    // macOS subscribes the terminals it has a surface for after the snapshot. A surface mounted
    // after that consumes the existing stream instead of replacing it and replaying the tail a
    // second time, unless the stream's output went nowhere because no surface existed yet.
    guard !terminalStreams.contains(paneId) || terminalsWithDroppedOutput.contains(paneId) else {
      return
    }
    perform { try await self.subscribe(paneId) }
  }
  public func gapText(for paneId: String) -> String? { terminalGapTexts[paneId] }
  func claimTerminalOutput(owner: AnyObject, sink: @escaping (Data, Bool) -> Void) {
    terminalSinks.claimSelected(owner: owner, sink: sink)
  }
  func releaseTerminalOutput(owner: AnyObject) { terminalSinks.releaseSelected(owner: owner) }
  func claimTerminalOutput(
    paneId: String, owner: AnyObject, sink: @escaping (Data, Bool) -> Void
  ) {
    terminalSinks.claim(paneId: paneId, owner: owner, sink: sink)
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
  var terminalOutputSinkCount: Int { terminalSinks.count }
  /// The pane's stream is gone: a subscribe waiting for its replay stops waiting.
  func forgetTerminalStream(_ paneId: String) {
    terminalStreams.remove(paneId)
    replayGate.replayEnded(paneId)
  }
  /// Whether something shows the pane's output: a surface that claimed it, or the one sink that
  /// follows the selection (a paired device's screen, which a Mac build of the client also has).
  func hasTerminalSurface(_ paneId: String) -> Bool {
    terminalSinks.hasSink(paneId) || (paneId == selectedPaneId && terminalOutput != nil)
  }

  func discardTerminalPane(_ paneId: String) {
    terminalStreams.remove(paneId)
    terminalSubscriptionsInFlight.remove(paneId)
    terminalsWithDroppedOutput.remove(paneId)
    replayGate.replayEnded(paneId)
    terminalSinks.remove(paneId)
    resizeTasks.removeValue(forKey: paneId)?.cancel()
    resizeGenerations.removeValue(forKey: paneId)
    #if os(macOS)
      terminalViewRegistry.remove(paneId)
    #endif
  }
  public func setWorkspacePaneLayout(
    workspaceId: String, state: PaneLayoutState
  ) async throws -> Workspace {
    let result = try await mutation(
      .workspaceLayoutSet,
      WorkspaceLayoutSetParams(
        workspaceId: workspaceId, layout: try state.envelope(),
        idempotencyKey: UUID().uuidString))
    return try result.decoded(WorkspaceLayoutSetResult.self).workspace
  }
  public func closeWorkspace(_ workspaceId: String) async throws {
    _ = try await mutation(
      .workspaceClose,
      WorkspaceCloseParams(
        workspaceId: workspaceId, idempotencyKey: UUID().uuidString))
  }
  public func paneLayoutState(for workspace: Workspace) -> PaneLayoutState {
    PaneLayoutState(
      workspaceLayout: workspace.layout,
      livePanes: layoutPanes(panes.filter { $0.workspaceId == workspace.workspaceId }))
  }
  private func synchronizePaneLayout(_ workspace: Workspace) {
    paneLayouts.synchronize(
      workspaceId: workspace.workspaceId, confirmed: paneLayoutState(for: workspace))
  }
  public func closePane(_ id: String) {
    perform {
      _ = try await self.mutation(
        .paneClose, PaneCloseParams(paneId: id, idempotencyKey: UUID().uuidString))
    }
  }
  public func input(_ data: Data) {
    guard let pane = selectedPaneId else { return }
    input(data, paneId: pane)
  }
  func input(_ data: Data, paneId pane: String) {
    guard connected, selectedPaneId == pane,
      panes.contains(where: { $0.paneId == pane && $0.mode == .terminal }), !data.isEmpty
    else { return }
    if !terminalInput.enqueue(data, paneId: pane) {
      problem = "Input is too large. Wait for the keyboard queue to empty."
    }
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
      } catch is CancellationError {} catch { problem = error.localizedDescription }
      if resizeGenerations[pane] == generation {
        resizeTasks.removeValue(forKey: pane)
        resizeGenerations.removeValue(forKey: pane)
      }
    }
  }
  /// Runs `action` without waiting for it; a failure becomes the visible `problem`.
  public func perform(_ action: @escaping @MainActor () async throws -> Void) {
    Task { do { try await action() } catch { self.problem = error.localizedDescription } }
  }
}
