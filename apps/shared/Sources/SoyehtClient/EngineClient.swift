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
  var storedPairRequests: [PairPrompt] = []
  var decidingPairRequests: Set<String> = []
  public internal(set) var pairRequests: [PairPrompt] {
    get { storedPairRequests.filter { !decidingPairRequests.contains($0.requestId) } }
    set { storedPairRequests = newValue }
  }
  /// Each agent pane is observed on its own (`AgentPaneStore`): a chunk for one pane redraws that
  /// pane's views and no other.
  public let agentPanes = AgentPaneStore()
  /// The message each pane sent or received a moment ago, for its header (`AgentMessageFlowStore`).
  public let messageFlows = AgentMessageFlowStore()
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
  public internal(set) var tasks: [TaskRecord] = [] { didSet { raceIndex = .init(tasks) } }
  var raceIndex = HarnessRace.Index()
  public internal(set) var taskDetails: [TaskKey: TaskShowResult] = [:]
  /// Tasks whose details changed since they were last asked for.
  var taskDetailsBehind: Set<TaskKey> = []
  /// Tasks whose dispatch or state move is on its way to the engine.
  public internal(set) var tasksInFlight: Set<TaskKey> = []
  /// Tasks with a comment on its way to the engine.
  public internal(set) var taskCommentsInFlight: Set<TaskKey> = []
  /// The task whose detail is open. A refusal about it is told in `openTaskRefusal`, because the
  /// window's own alert waits behind a sheet.
  public var openTask: TaskKey? { didSet { openTaskRefusal = nil } }
  public internal(set) var openTaskRefusal: String?
  /// The comment being written on each task, kept while its detail is closed.
  public var taskCommentDrafts: [TaskKey: String] = [:]
  public internal(set) var attentionByWorkspace: [String: [AttentionItem]] = [:]
  public internal(set) var paneLoops: [String: LoopConfig] = [:]
  /// The usage readings of the providers; the client asks the engine, the replica keeps them.
  public let usage = UsageReplica()
  /// Whether this computer is kept awake for the agents (contract 27); the client asks the engine,
  /// the replica keeps the answers.
  public let power = PowerReplica()
  /// The `move.updated` events this connection received, for the carrier of a move to read.
  public let moves = MoveInbox()
  /// The moves that are not final, for the banner of one that did not finish (contract 26).
  public internal(set) var openMoves = MoveOpenMoves()
  /// The computers a session of this engine could move to: `MachineRegistry` gives it to every
  /// client it holds, and what it reads there is observed. With none, "Move to…" is not offered.
  public internal(set) var moveRoute: (@MainActor () -> MoveRoute?)?
  /// The trust of each open workspace's folder; the client asks the engine, the replica keeps it.
  public let projectTrust = ProjectTrustReplica()
  /// The avatars: the library and the avatar each workspace has (contract 19).
  public let avatars = AvatarReplica()
  /// What making a face needs on the engine: the image providers and the face models.
  public let avatarFace = AvatarFaceReplica()
  public let renderedViews = RenderedViewReplica()
  /// The panes this paired device sizes to its own screen (contract 28, section 6).
  @ObservationIgnored public private(set) lazy var paneSizes = PaneSizeClaims(control: self)
  /// Terminal panes whose `pane.size.release` is on its way from a click on the computer.
  var releasingPaneSizes: Set<String> = []
  /// Keys of window actions waiting on the engine (pane split, workspace close, web link).
  public private(set) var actionsInFlight: Set<String> = []

  /// Runs `work` once for `key` while it has no answer; returns false if already in flight.
  @discardableResult
  public func runOnce(_ key: String, _ work: @escaping @MainActor () async -> Void) -> Bool {
    guard actionsInFlight.insert(key).inserted else { return false }
    Task { @MainActor in
      defer { self.actionsInFlight.remove(key) }
      await work()
    }
    return true
  }
  /// In-flight Paste/Dismiss call and failure notice per terminal pane.
  var terminalMessageCalls: [String: TerminalMessageCallState] = [:]
  /// The conversations with the avatars, one per avatar pane.
  public let avatarPanes = AvatarPanes()
  /// The packages of the avatars this device keeps and relays.
  public let avatarPackages = AvatarPackageLibrary()
  public internal(set) var slashSources = SlashSources()
  public internal(set) var editorFiles: [String: EditorFileView] = [:]
  public internal(set) var editorNavigationTarget: EditorNavigationTarget?
  @ObservationIgnored public private(set) lazy var editorPlaces = EditorPlaces { [weak self] in
    self?.editorFiles[$0] != nil
  }
  #if os(macOS)
    @ObservationIgnored let paneKeyboards = PaneKeyboards()
  #endif
  public internal(set) var editorWorkspace = EditorWorkspaceReplica()
  public internal(set) var writingDocuments: [String: WritingDocumentView] = [:]
  public internal(set) var webPanes: [String: WebPaneView] = [:]
  public internal(set) var localServers: [LocalServer] = []
  public internal(set) var connected = false
  public internal(set) var connectionRevision: UInt64 = 0
  /// The writing pane the current connection reads, until that pane's own load has asked.
  @ObservationIgnored var writingPaneReadByConnection: String?
  /// Per agent pane, how many times the engine loaded its session again: it replays the stored
  /// transcript with ids of its own, so what a follower reads then is not news.
  var agentSessionStarts: [String: UInt64] = [:]

  /// What changes each time an agent pane is read again for a reason of its own.
  func agentReadEpoch(of paneId: String) -> AvatarReadEpoch {
    AvatarReadEpoch(connection: connectionRevision, replays: agentSessionStarts[paneId] ?? 0)
  }
  /// The refusal that made the saved access no good, when one did (`credentialRejected`).
  public internal(set) var credentialRejection: CredentialRefusal?
  /// Why the route stopped and waits for the person ("Try again", or confirming a changed engine);
  /// `nil` while it is connected, connecting, or dialled again by a timer.
  public internal(set) var routeProblem: ClientFailure?
  public internal(set) var connectionText = ActiveProfile.values.connectingText
  public var problem: String? { didSet { problemIsLostConnection = false } }
  /// Whether `problem` says that the connection was lost (`tell`), which stops being true when it
  /// returns. Any other problem waits for the person to dismiss it.
  @ObservationIgnored private(set) var problemIsLostConnection = false
  /// How many failures of loads nobody asked for were only logged (`settleUnrequested`).
  @ObservationIgnored var quietFailures = 0
  /// The reads of a pane that wait for one another (`refresh(onPane:coalescing:)`).
  @ObservationIgnored let readFlights = ReadFlights()
  var backgroundLoads: [BackgroundLoad: BackgroundLoadRecord] = [:]
  /// The workspace the window was put on; views read `shownWorkspaceId`.
  public internal(set) var windowWorkspaceId: String?
  public internal(set) var selectedPaneId: String? {
    didSet {
      if let pane = paneStore.allUntracked.first(where: { $0.paneId == selectedPaneId }) {
        workspaceReturns.selected(pane)
      }
    }
  }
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
  /// True after a shown code ended by expiry or connection loss, until a new one starts or closes.
  public internal(set) var pairCodeExpired = false
  /// What the pairing sheet says when one of its calls did not succeed.
  @ObservationIgnored public let pairingFailure = SheetFailure()
  /// What became of the pairing window: its own, so no other call of the sheet clears it.
  @ObservationIgnored public let pairingStart = SheetFailure()
  @ObservationIgnored var pairingStarts = 0
  @ObservationIgnored var pairingClosings = 0
  @ObservationIgnored var pairCodeExpiry: Task<Void, Never>?
  @ObservationIgnored var waitForPairingExpiry: @MainActor (Duration) async -> Bool = { duration in
    do { try await Task.sleep(for: duration) } catch { return false }
    return true
  }
  /// Whether paired devices can reach the engine; `nil` until the engine says.
  public internal(set) var reachability: EngineReachability?
  public internal(set) var connectionActor: Actor?
  public internal(set) var machineName: String?
  public internal(set) var remote = RemoteMachineState()
  public internal(set) var drafts: AgentPromptDrafts = .shared
  @ObservationIgnored var paneFaces: PaneFaceStore = .shared
  public internal(set) var engineCapabilities: Set<String> = []
  /// What the engine offered when it last greeted this client, kept when the connection drops;
  /// none while it has not answered.
  public internal(set) var lastOffered: Set<String>?
  @ObservationIgnored let terminalSinks = TerminalOutputSinks()
  #if os(macOS)
    @ObservationIgnored let terminalViewRegistry = MacTerminalViewRegistry()
    @ObservationIgnored public let editorViews = PaneViewKeeper()
  #endif
  public internal(set) var terminalOutput: ((Data, Bool) -> Void)? {
    get { terminalSinks.selected }
    set { terminalSinks.selected = newValue }
  }
  /// The wire and the requests waiting on it, used off the main actor too.
  @ObservationIgnored let channel = RequestChannel()
  var wire: Wire? { channel.wire }
  /// Whether a request sent now can arrive. The wire of a connection that just failed is closed
  /// before `connected` says so, and a try on it would be spent for nothing.
  var canReachEngine: Bool { connected && wire?.isOpen != false }
  #if DEBUG
    @ObservationIgnored var requestStub: RequestStub?
  #endif
  @ObservationIgnored var lifecycle: Task<Void, Never>?
  private var pending: PendingRequests { channel.pending }
  @ObservationIgnored private var snapshot = SnapshotAssembly()
  /// Not observed: positions move with every chunk. A view reads `terminalGapTexts`.
  @ObservationIgnored var terminalStreams = TerminalStreamReplica() { didSet { syncGapTexts() } }
  var terminalGapTexts: [String: String] = [:]
  /// In-flight terminal subscribes; `true` when another subscribe was asked while in flight.
  @ObservationIgnored var terminalSubscriptionsInFlight: [String: Bool] = [:]
  /// One terminal replay at a time on the connection (`TerminalReplayGate`).
  @ObservationIgnored var replayGate = TerminalReplayGate()
  /// Terminals whose output reached no surface, so the surface that claims the pane next starts
  /// without it and must ask for the screen again.
  @ObservationIgnored var terminalsWithDroppedOutput: Set<String> = []
  @ObservationIgnored private var cursor: UInt64 = 0
  /// Unapplied output a connection may hold before it ends (a test lowers it).
  @ObservationIgnored var incomingQueueBytes = ClientPolicy.capsIncomingQueueBytes
  /// How long a connection waits for the engine's greeting (a test raises it off the main actor).
  @ObservationIgnored var greetingTimeout: Duration = SoyehtClient.greetingTimeout
  /// Terminal input leaves from its own task, never behind the main actor.
  @ObservationIgnored lazy var terminalInput = TerminalInputQueue.sending(
    through: channel, isConnected: { [weak self] in await self?.canReachEngine == true },
    failed: { [weak self] in
      let text = $0.localizedDescription
      Task { @MainActor in self?.problem = text }
    })
  @ObservationIgnored var resizeTasks: [String: Task<Void, Never>] = [:]
  @ObservationIgnored var resizeGenerations: [String: UInt64] = [:]
  @ObservationIgnored var webHostTasks: [String: Task<Void, Never>] = [:]
  @ObservationIgnored var responseAttachments = ResponseAttachmentAssembly()
  /// Panes the engine closed since the last snapshot; a late event about one never brings it back.
  @ObservationIgnored var closedPaneIds: Set<String> = []
  /// Workspaces closed since the last snapshot; late task or attention answers cannot restore them.
  @ObservationIgnored var closedWorkspaceIds: Set<String> = []
  /// The order of the workspaces when a paired device last dropped them with its connection.
  @ObservationIgnored private var droppedWorkspaceOrder: [String] = []
  @ObservationIgnored var workspaceReturns = WorkspaceReturns()
  @ObservationIgnored var agentTranscriptRevisions: [String: UInt64] = [:]
  @ObservationIgnored lazy var partials = AgentPartialFlusher(self)
  @ObservationIgnored var agentTranscriptLoadsInFlight: [String: UInt64] = [:]
  @ObservationIgnored var harnessRefreshGeneration: UInt64 = 0
  /// How often the person typed in a file of each workspace: a close that waits looks at it.
  @ObservationIgnored var typedInWorkspace: [String: UInt64] = [:]
  @ObservationIgnored var modelRefreshGenerations: [String: UInt64] = [:]
  @ObservationIgnored var editorWriteQueues: [String: EditorWriteQueue] = [:]
  /// Set while a quit is decided (`QuitRule`): no typed text is dropped meanwhile.
  @ObservationIgnored var keepsRefusedEdits = false
  @ObservationIgnored var editorWriteTasks: [String: Task<Void, Never>] = [:]
  @ObservationIgnored var editorRefreshTasks: [String: Task<Void, Never>] = [:]
  @ObservationIgnored var editorRefreshGeneration: [String: UInt64] = [:]
  /// Moves when a page of a file is asked for and when it is taken.
  @ObservationIgnored var editorPageTurns: [String: UInt64] = [:]
  /// What the turns and generations above are numbered from: a number is never given out twice.
  @ObservationIgnored var editorReadClock: UInt64 = 0
  /// How many pages a command of the person is waiting for, by file.
  @ObservationIgnored var editorCommandReads: [String: Int] = [:]
  /// The line a scroll asked for while a command was reading, and the page it was worked out from.
  @ObservationIgnored var editorDroppedScrolls: [String: (line: UInt32, page: UInt64)] = [:]
  @ObservationIgnored var writingHistoryHolds: [String: WritingHistoryHold] = [:]
  /// How many times an Undo or a Redo of a writing pane was asked, by file.
  @ObservationIgnored var writingHistoryAsks: [String: Int] = [:]
  @ObservationIgnored lazy var writingCounts = WritingCounts(self)
  @ObservationIgnored let socket: String
  @ObservationIgnored let credential: DeviceCredential?
  @ObservationIgnored let webHost: (any WebHostPort)?
  @ObservationIgnored var webHostRefused = false
  /// How a remote machine is reached by `ssh`, when it is.
  @ObservationIgnored let bridge: SSHBridge?
  /// Decides whether the engine id this connection claims may be used (`EngineGate`).
  @ObservationIgnored public var identityGate: EngineGate?
  /// What the client holds of the wakes it was told of (`systemWoke`).
  @ObservationIgnored var wake = WakeState()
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
          if self.connected { backoff.reset() }
          let error = self.routeFailure(error)
          self.connectionText = error.localizedDescription
          if case ClientFailure.remote(let kind, _, _) = error {
            // Another Mac app already hosts the browser: connect without claiming it.
            if kind == ErrorKind.web_host_unavailable.rawValue { self.webHostRefused = true }
            if self.pairedDevice && ClientFailure.refusesCredential(kind: kind) {
              self.credentialRejection = CredentialRefusal(
                kind: kind, said: error.localizedDescription)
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
    (connected, engineCapabilities, remote.hasEnded, remote.dialling) = (false, [], true, false)
    // A sheet that is closing has no expiry any more, and nothing to say.
    if pairCodeExpiry != nil { expirePairCode() }
    resetAgentSession()
    holdEditorWrites()
    for task in editorRefreshTasks.values { task.cancel() }
    editorRefreshTasks.removeAll()
    editorRefreshGeneration.removeAll()
    editorPageTurns.removeAll()
    editorCommandReads.removeAll()
    editorDroppedScrolls.removeAll()
    writingCounts.stop()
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
      terminalMessageCalls = [:]
      if !workspaces.isEmpty { droppedWorkspaceOrder = workspaces.map(\.workspaceId) }
      workspaces = []
      paneLayouts.removeAll()
      editorWorkspace.retainOnly([])
      agentPanes.removeAll()
      messageFlows.removeAll()
      agentWebDrafts = [:]
      tasks = []
      taskDetails = [:]
      attentionByWorkspace = [:]
      paneLoops = [:]
      for replica in replicas { replica.reset() }
      // Text the engine never got is only here, so its page stays, with the structure it is drawn
      // from: refused on the next connection, it has to be on screen to be copied.
      editorFiles = editorFiles.filter { hasUnacknowledgedEdits($0.key) }
      writingDocuments = writingDocuments.filter { hasUnacknowledgedEdits($0.key) }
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
    (wake.requested, wake.pressed, remote.dialling) = (false, false, true)
    let wire = makeWire()
    channel.dial(wire)
    // The wire ends with this session, attached or not: no `ssh` is left running (section 4.5).
    defer { channel.close(dialled: wire) }
    try Task.checkCancellation()
    try await wire.open(greetingTimeout: greetingTimeout)
    let challenge = try await wire.next()
    guard challenge.kind == 1 else { throw ClientFailure.invalidFrame }
    let first = try JSONDecoder().decode(JsonValue.self, from: challenge.payload)
    guard first["method"].eventName == .authChallenge else { throw ClientFailure.invalidFrame }
    // What the engine says it is is a claim the owner may refuse before anything is sent.
    if credential == nil, identityGate != nil { try admit(claim: first["params"]) }
    // Nothing a caller asks reaches the engine before that verdict: the wire is attached only now.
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
    await power.load(through: self)
    try Task.checkCancellation()
    try await avatars.load(from: self)
    await avatarFace.load(from: self)
    try Task.checkCancellation()
    avatarPanes.settle(in: self)
    avatarPackages.settle(in: self, listed: true)
    if route == .local { try await loadLocalServers() }
    try await settleConnection()
    await reloadSkills()
    if remote.isRemote { await checkLogoutBehaviour() }
    if let error = await applier.value { throw error }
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
  /// Retry only connection loss, with the same mutation parameters and idempotency key. `stalled`
  /// hears of each try that failed and is followed by another.
  func mutation<T: Encodable>(
    _ method: RequestMethod, _ params: T, timeoutSeconds: Double = defaultRequestTimeout,
    attachments: [WebHostAttachment] = [], stalled: () -> Void = {}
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
        stalled()
        for _ in 0..<120 {
          if canReachEngine { break }
          try await Task.sleep(for: .milliseconds(100))
        }
      }
    }
    throw ClientFailure.disconnected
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
    case .paneMessage: try applyPaneMessage(params)
    case .workspaceCreated, .workspaceRenamed, .workspaceLayoutUpdated:
      let workspace = try params["workspace"].decoded(Workspace.self)
      if upsertWorkspace(workspace) { synchronizePaneLayout(workspace) }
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
    case .streamResized: try terminalStreams.resized(params.decoded(StreamResizedEvent.self))
    case .streamReplayDone:
      if let paneId = try terminalStreams.finish(params.decoded(StreamReplayDoneEvent.self)) {
        tellTerminalSize(.replayOver, paneId: paneId)
        replayGate.replayEnded(paneId)
      }
    case .devicePairRequested, .devicePaired, .deviceRevoked:
      try applyDeviceEvent(eventName, params)
    case .paneUpdate, .panePermissionRequested, .panePermissionAnswered,
      .paneElicitationRequested, .paneElicitationAnswered, .paneQueued,
      .paneQueuePaused, .paneQueueResumed, .paneSessionStarted, .paneSessionReset, .paneTurnEnded,
      .paneSessionLost, .paneNeedsLogin, .paneAuthFinished, .paneConfigFailed,
      .paneHarnessSwitchStarted, .paneHarnessSwitchDone, .paneHarnessSwitchFailed:
      try applyAgentEvent(eventName, params)
    case .taskCreated, .taskMoved, .taskClaimed, .taskReleased, .taskCommented,
      .taskSubitemChanged, .taskBlocked, .taskUnblocked, .taskPhraseChanged,
      .taskUpdated, .taskAttention:
      try applyTaskEvent(eventName, params)
    case .attentionChanged: try applyAttentionEvent(params)
    case .loopTick, .loopStopped: try applyLoopEvent(eventName, params)
    case .usageChanged, .projectTrustChanged, .powerChanged, .paneViewChanged:
      try applyReplica(eventName, params)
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
      // The progress of a move is told by the phases of its updates (contract 26).
      .moveProgress:
      break
    case .writingChanged: try applyWritingEvent(params)
    case .moveUpdated:
      moves.accept(eventName, params)
      openMoves.accept(eventName, params)
    }
  }

  func applyWorkspaceClosed(_ params: JsonValue) {
    let workspaceId = params["workspaceId"].string
    // Before it leaves the list, which says which workspace is its neighbour.
    if let workspaceId { leaveWorkspace(workspaceId) }
    workspaces.removeAll { $0.workspaceId == workspaceId }
    forgetWorkspace(workspaceId)
  }

  func acceptPane(_ pane: Pane) {
    var pane = pane
    if pane.terminalMessages == nil, let existing = self.pane(pane.paneId)?.terminalMessages {
      pane.terminalMessages = existing
    }
    guard upsertPane(pane) else { return }
    #if os(macOS)
      if pane.mode == .terminal, connected, !terminalStreams.contains(pane.paneId) {
        refresh(onPane: pane.paneId) { try await self.subscribe(pane.paneId) }
      }
    #endif
    if pane.mode == .agent {
      if agentPanes.noteSession(of: pane) { readShownAgent(pane.paneId) }
      avatarPanes.settle(in: self)
    }
    upsertWebPane(pane)
  }

  @discardableResult func upsertWorkspace(_ workspace: Workspace) -> Bool {
    guard !closedWorkspaceIds.contains(workspace.workspaceId) else { return false }
    if let index = workspaces.firstIndex(where: { $0.workspaceId == workspace.workspaceId }) {
      workspaces[index] = workspace
    } else {
      workspaces.append(workspace)
    }
    pinWindowWorkspace()
    return true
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
    let previousPaneIds = Set(paneStore.allUntracked.map(\.paneId))
    self.panes = panes
    closedPaneIds.removeAll()
    closedWorkspaceIds.removeAll()
    let terminalPaneIds = Set(panes.lazy.filter { $0.mode == .terminal }.map(\.paneId))
    terminalStreams.retainOnly(terminalPaneIds)
    terminalSinks.retainOnly(terminalPaneIds)
    terminalsWithDroppedOutput.formIntersection(terminalPaneIds)
    // What a call over the last connection failed with says nothing of this one.
    terminalMessageCalls = terminalMessageCalls.filter { paneId, call in
      call.busy && terminalPaneIds.contains(paneId)
        && !(panes.first { $0.paneId == paneId }?.terminalMessages?.isEmpty ?? true)
    }
    for paneId in resizeTasks.keys.filter({ !terminalPaneIds.contains($0) }) {
      resizeTasks.removeValue(forKey: paneId)?.cancel()
      resizeGenerations.removeValue(forKey: paneId)
    }
    #if os(macOS)
      terminalViewRegistry.retainOnly(terminalPaneIds)
    #endif
    let previousOrder =
      self.workspaces.isEmpty ? droppedWorkspaceOrder : self.workspaces.map(\.workspaceId)
    self.workspaces = workspaces
    let workspaceIds = Set(workspaces.map(\.workspaceId))
    let paneIds = Set(panes.map(\.paneId))
    paneLayouts.retainOnly(workspaceIds: workspaceIds)
    workspaceReturns.retain(workspaceIds: workspaceIds, paneIds: paneIds)
    retainSnapshot(workspaceIds: workspaceIds, paneIds: paneIds)
    for workspace in workspaces { synchronizePaneLayout(workspace) }
    try applyAgentSnapshot(sections, panes: panes)
    try applyTaskSnapshot(sections, panes: panes)
    try applyEditorSnapshot(sections, panes: panes)
    try applyWritingSnapshot(sections, panes: panes)
    try applyProjectTrustSnapshot(sections)
    try openMoves.load(sections)
    applyWebSnapshot(panes: panes)
    drafts.retainOnly(paneIds)
    for paneId in previousPaneIds where !paneIds.contains(paneId) {
      paneFaces.forget(paneId)
    }
    pairRequests = requests
    cursor = UInt64(result.cursor)!
    settleWindowWorkspace(previousOrder: previousOrder, engineFocus: result.focus)
    snapshot = SnapshotAssembly()
  }
  /// The person goes to a pane: the window shows its workspace.
  public func select(_ paneId: String?) {
    if let pane = panes.first(where: { $0.paneId == paneId }) { showWorkspace(pane.workspaceId) }
    moveSelection(to: paneId)
  }

  /// Selects a pane and leaves the window where it is, for a choice the person did not make.
  func moveSelection(to paneId: String?) {
    guard selectedPaneId != paneId else { return }
    let old = selectedPaneId
    selectedPaneId = paneId
    #if os(macOS)
      if let old { drafts.leave(old) }
      paneKeyboards.select(paneId)
    #else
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
            // A screen that shows one terminal at a time was emptied above.
            let shown = Self.followsEveryTerminal || self.terminalPresenters.isPresented(paneId)
            if !shown || self.needsTerminalStream(paneId) { try await self.subscribe(paneId) }
          case .agent:
            await self.hydratePresentedAgentPanes([
              PresentedPane(paneId: paneId, isVisible: true)
            ])
          case .editor: await self.loadEditorPane(paneId)
          case .web: break
          case .writing: await self.loadShownWritingPane(paneId)
          }
        }
      }
    }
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
  public static func closePaneKey(_ paneId: String) -> String { "close-pane:\(paneId)" }
  public static func closeWorkspaceKey(_ workspaceId: String) -> String {
    "close-workspace:\(workspaceId)"
  }
  public func closeWorkspace(_ workspaceId: String) async throws {
    let key = Self.closeWorkspaceKey(workspaceId)
    guard actionsInFlight.insert(key).inserted else { return }
    defer { actionsInFlight.remove(key) }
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
  func synchronizePaneLayout(_ workspace: Workspace) {
    paneLayouts.synchronize(
      workspaceId: workspace.workspaceId, confirmed: paneLayoutState(for: workspace))
  }
  func closePane(_ id: String, stalled: () -> Void) async throws {
    let key = Self.closePaneKey(id)
    guard actionsInFlight.insert(key).inserted else { return }
    defer { actionsInFlight.remove(key) }
    _ = try await mutation(
      .paneClose, PaneCloseParams(paneId: id, idempotencyKey: UUID().uuidString), stalled: stalled)
  }
  /// Runs `action` without waiting for it; a failure becomes the visible `problem`.
  public func perform(_ action: @escaping @MainActor () async throws -> Void) {
    Task { do { try await action() } catch { self.tell(error) } }
  }

  /// Shows the person a failure of something they asked for.
  func tell(_ error: any Error) {
    problem = error.localizedDescription
    if case ClientFailure.disconnected = error { problemIsLostConnection = true }
  }
}
