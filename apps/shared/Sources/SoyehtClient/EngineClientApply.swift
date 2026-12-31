import Foundation
import SoyehtProtocol

#if os(macOS)
  import AppKit
#endif

extension EngineClient {
  /// Applies what the reader queued, in order, giving the window a turn every
  /// `ClientPolicy.applyBudgetMs`; what is not applied when the connection ends fails its requests.
  func apply(_ queue: IncomingQueue, from wire: Wire) async -> Error? {
    let budget = Duration.milliseconds(ClientPolicy.applyBudgetMs)
    let clock = ContinuousClock()
    while true {
      let batch = await queue.next()
      if batch.isEmpty {
        // The queue ended because the backlog passed its limit: say so, and resynchronize.
        if let error = queue.failure, self.wire === wire {
          wire.close()
          channel.pending.failAll(ClientFailure.disconnected)
          return error
        }
        return nil
      }
      var sliceStart = clock.now
      for (index, item) in batch.enumerated() {
        guard self.wire === wire else {
          Self.abandon(batch[index...])
          return nil
        }
        do {
          try receive(item)
        } catch {
          Self.abandon(batch[(index + 1)...])
          wire.close()
          // An answer read meanwhile is applied by nobody: its caller must not wait for ever.
          queue.finish()
          channel.pending.failAll(ClientFailure.disconnected)
          return error
        }
        // A caller resumed by this answer goes before the frames behind it (ADR 0173).
        if case .reply(let request, _) = item {
          await request.acknowledged.wait()
          sliceStart = clock.now
        } else if clock.now - sliceStart >= budget {
          await Task.yield()
          sliceStart = clock.now
        }
      }
    }
  }

  /// Fails the requests whose answers were read and will not be applied.
  private static func abandon(_ items: ArraySlice<Incoming>) {
    for case .reply(let request, _) in items {
      request.continuation.resume(throwing: ClientFailure.disconnected)
    }
  }

  func receive(_ incoming: Incoming) throws {
    switch incoming {
    case .failure(let error): throw error
    case .reply(let request, let message): try complete(request, with: message)
    case .message(let message): try receive(message: message)
    case .other(let frame) where frame.kind == FrameKind.attachment:
      try responseAttachments.accept(frame)
    case .other(let frame) where frame.kind == FrameKind.terminal:
      if let delivery = try terminalStreams.accept(frame) {
        if terminalStreams.isReplaying(delivery.paneId) { replayGate.progress(delivery.paneId) }
        deliverTerminalOutput(delivery)
      }
    case .other: break
    }
  }

  /// Applies the answer to `request`, which the reader took out of `pending`, and resumes its
  /// caller.
  private func complete(_ request: PendingRequests.Entry, with message: JsonValue) throws {
    if message["error"] != .null {
      request.continuation.resume(
        throwing: RequestMethod.moveFamily.contains(request.method)
          ? ClientFailure.moveRemote(error: message) : ClientFailure.remote(error: message))
      return
    }
    let result = message["result"]
    do {
      let reference = try responseAttachmentReference(method: request.method, result: result)
      let attachment: WebHostAttachment?
      do {
        attachment = try reference.map {
          WebHostAttachment(reference: $0, bytes: try responseAttachments.commit($0))
        }
      } catch {
        // The attachment is not the one this answer names: that call fails, not the connection.
        request.continuation.resume(throwing: error)
        return
      }
      if request.method == .stateSnapshot { try applySnapshot(result) }
      if request.method == .paneStreamSubscribe,
        let paneId = request.params["paneId"].string
      {
        let info = try result.decoded(StreamInfo.self)
        // A close event can overtake an in-flight subscribe response. Do not resurrect stream
        // state after the pane (or its terminal role) has already disappeared.
        if panes.contains(where: { $0.paneId == paneId && $0.mode == .terminal }) {
          try terminalStreams.install(paneId: paneId, info: info)
        }
      }
      request.continuation.resume(
        returning: EngineResponse(value: result, attachment: attachment)
      )
    } catch {
      request.continuation.resume(throwing: error)
      throw error
    }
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
          if let changed = self.pane(event.paneId) { renderedViews.paneChanged(changed) }
        }
        if pane.mode == .agent && event.state == .dead { refreshHarnesses() }
      }
    default: break
    }
  }
}

// The route the connection takes, how it ends, and what wakes it (contract 22).
extension EngineClient {
  /// A web pane's command the engine asks of the client, which the web host draws.
  func acceptWebHostRequest(_ message: JsonValue) throws -> Bool {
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
  public var route: EngineRouteKind { pairedDevice ? .paired : bridge == nil ? .local : .ssh }

  /// A client that reaches the engine of another machine through `ssh`.
  public convenience init(ssh target: SSHTarget, launcher: any ProgramLauncher) {
    self.init(bridge: SSHBridge(target: target, launcher: launcher))
  }

  /// The `hello` of a connection that is not a paired device's. The web host is offered on the
  /// local route only: on `ssh` the engine would accept it, because the connection is the local
  /// human's, so the rule is the client's (contract 22, section 7).
  var helloParams: HelloParams {
    .mac(capabilities: route == .local && webHost != nil && !webHostRefused ? [.web_host] : nil)
  }

  func makeWire() -> Wire {
    if let credential { return Wire(url: credential.address) }
    if let bridge {
      return Wire(transport: SSHRouteTransport(target: bridge.target, launcher: bridge.launcher))
    }
    return Wire(socket: socket)
  }

  /// Applies the owner's verdict on the engine id the engine claimed in `auth.challenge`.
  func admit(claim params: JsonValue) throws {
    try admit(engineId: params.decoded(AuthChallengeEvent.self).engineId)
  }

  /// How a connection ended, as the route says it. A `hello` that an engine of another version
  /// refuses ends an `ssh` route with the reason `version`, which waits for the person (contract
  /// 22, section 4.5): it would be refused again. A paired machine's connection ends with the
  /// reason of `contracts/vectors/paired-route.json` (`PairedRouteEnd`), which is also what the
  /// window says of the machine (`remote.lastEnd`).
  func routeFailure(_ error: Error) -> Error {
    if route == .paired, remote.isRemote, let credential {
      // What this end says replaces what the last one said, even when it says nothing.
      let reason = PairedRouteEnd.reason(
        of: error, wasUp: connected, address: credential.address)
      remote.lastEnd = reason
      guard let reason else { return error }
      // Only the engine's own `unauthorized` says this device is gone from its list.
      if case ClientFailure.remote(ErrorKind.unauthorized.rawValue, _, _) = error {
        remote.deviceRevoked = true
      }
      return ClientFailure.route(reason, kind: nil)
    }
    if pairedDevice,
      case ClientFailure.remote(ErrorKind.connection_limit_reached.rawValue, _, _) = error
    {
      // The engine checks the limit after the device's proof, so the access is good: an earlier
      // refusal is over, the timer dials again and the person reads the shared words.
      credentialRejection = nil
      return ClientFailure.remote(
        ErrorKind.connection_limit_reached.rawValue, ClientPolicy.deviceConnectionLimit)
    }
    guard route == .ssh else { return error }
    if case ClientFailure.unsupportedProtocolVersion = error {
      return ClientFailure.route(.version, kind: nil)
    }
    guard case ClientFailure.remote(let kind, _, _) = error,
      kind == ErrorKind.protocol_version_unsupported.rawValue
    else { return error }
    return ClientFailure.route(.version, kind: kind)
  }

  func admit(engineId: String) throws {
    guard let gate = identityGate else { return }
    switch gate(engineId) {
    case .admitted: break
    case .changed: throw ClientFailure.engine(.changed(engineId: engineId))
    case .sameEngine: throw ClientFailure.engine(.sameEngine)
    }
  }

  /// Whether the connection loop stops after `error` and waits for the person: every reason of a
  /// route except a lost line, and an engine id that cannot be used.
  func stopsRetrying(after error: Error) -> Bool {
    guard let failure = error as? ClientFailure else { return false }
    switch failure {
    case .route(let reason, _) where reason.retriedByTimer: return false
    case .route, .engine:
      routeProblem = failure
      return true
    default: return false
    }
  }

  /// Stops the route for a reason that waits for the person, and sends the engine nothing more.
  func endRoute(with failure: ClientFailure) {
    lifecycle?.cancel()
    lifecycle = nil
    routeProblem = failure
    connectionText = failure.localizedDescription
    disconnect()
  }

  /// The person's "Try again". A route that stopped for a reason of its own is dialled once
  /// more. One that waits for its next dial is dialled now, without the floor that keeps the
  /// dials of wakes apart, and one that is live is asked as a wake asks it. It never adds a dial
  /// or a probe beside the one in flight.
  public func retry() {
    if routeProblem != nil {
      routeProblem = nil
      lifecycle?.cancel()
      lifecycle = nil
      start()
    } else if connected {
      systemWoke()
    } else if lifecycle != nil, !remote.dialling {
      remote.dialling = true
      wake.pressRetry()
    }
  }

  /// The client's system woke, or says that its network path changed (contract 22, section 8):
  /// a route that is waiting is dialled at once, and one that is live is asked one cheap request
  /// and ended, then dialled at once, when it does not answer.
  public func systemWoke() { systemWoke(probe: ReconnectBackoff.liveProbe.deadline) }

  func systemWoke(probe: Duration) {
    guard lifecycle != nil, routeProblem == nil else { return }
    guard connected else {
      wake.requestWake()
      return
    }
    // One probe at a time: a path that keeps changing is one question, not one for each change.
    guard !wake.probing else { return }
    wake.probing = true
    Task { [weak self] in
      guard let self else { return }
      defer { self.wake.probing = false }
      _ = await self.engineAnswers(within: probe)
    }
  }

  /// Asks the engine one cheap request. No answer in time ends the line, which is then dialled at
  /// once; an error the engine sent is an answer.
  func engineAnswers(within deadline: Duration) async -> Bool {
    let revision = connectionRevision
    do {
      _ = try await request(
        ReconnectBackoff.liveProbe.method, .object([:]), timeoutSeconds: deadline.seconds,
        lane: .priority)
    } catch ClientFailure.requestTimeout {
      if connected, connectionRevision == revision {
        wake.requestWake()
        wire?.close()
      }
      return false
    } catch let failure as ClientFailure where failure.canRetry {
      // The line was lost, which the connection loop already handles: there is nothing to end.
      return false
    } catch {
      return true
    }
    return true
  }

  /// Waits `wait` before the next dial, sleeping once until the wait ends or a wake cancels it
  /// (or until `WakeState.dialFloor` allows a pending wake). `true` when it was woken, which
  /// starts the waits over.
  func rest(for wait: Duration) async throws -> Bool {
    let end = wake.clock.now().advanced(by: wait)
    while true {
      let now = wake.clock.now()
      guard now < end else { return false }
      if wake.takeForcedDial() { return true }
      let target = wake.wakeDeadline(before: end)
      // Main-actor isolation prevents a wake between the check above and storing the sleep task.
      let task = wake.sleep(for: now.duration(to: target))
      defer { wake.clearRest(task) }
      try await withTaskCancellationHandler {
        do {
          try await task.value
        } catch is CancellationError {
          // Only a cancelled lifecycle leaves rest; a wake cancels only `task`.
          try Task.checkCancellation()
        }
      } onCancel: {
        task.cancel()
      }
    }
  }
}

extension EngineClient {
  /// The saved access was refused and reconnecting is pointless until the person pairs again.
  public var credentialRejected: Bool { credentialRejection != nil }

  /// Whether this window draws the web panes of its engine: this computer's own engine's only.
  public var drawsWebPanes: Bool { !remote.isRemote }

  /// A web pane is drawn by the app on the machine of the engine, and this client asks a remote
  /// engine for none in this version (contract 22, section 7).
  func refuseOnRemote() throws {
    guard remote.isRemote else { return }
    throw ClientFailure.remote(
      ErrorKind.web_host_unavailable.rawValue, ClientPolicy.machineNoWebPane)
  }

  /// Queries `engine.status` for whether a remote engine keeps running after logout.
  private func readLogoutBehaviour() async throws {
    let status = try await request(
      .engineStatus, .object([:]), timeoutSeconds: ReconnectBackoff.liveProbe.deadline.seconds,
      lane: .priority
    )
    .decoded(EngineStatusResult.self)
    remote.keepsRunningAfterLogout = status.keepsRunningAfterLogout
  }

  /// Asks `engine.status` once after a connection to a remote engine, for what it says of the
  /// logout. An engine that does not answer in time says nothing: the warning is not shown.
  func checkLogoutBehaviour() async {
    do {
      try await readLogoutBehaviour()
    } catch {
      // The status is a courtesy of the machine's details; a failure of it is not the route's.
    }
  }

  /// Why a link of this engine's text is not opened on this computer, when it is not: an address
  /// of the machine itself (`localhost`, a loopback address) points at that machine, not here, and
  /// what is no web or mail address is not opened on another machine's word (`MachineAddress`,
  /// contract 22, section 7). A phone's engine is another computer too.
  func systemLinkRefusal(for url: URL) -> String? {
    guard remote.isRemote || pairedDevice else { return nil }
    return MachineAddress.refusal(of: url.absoluteString)?.text
  }

  /// Runs a request and shows a refusal of a remote engine in the client's words when it is the
  /// signed app's decision (`shownRefusal`).
  func refusalsShown<T>(of method: RequestMethod, _ body: () async throws -> T) async throws -> T {
    do { return try await body() } catch  where remote.isRemote {
      throw remote.shownRefusal(error, of: method, over: route)
    }
  }

  /// Opens a link on this computer through `open`, or says why it is not (`systemLinkRefusal`).
  public func openSystemLink(_ url: URL, using open: (URL) -> Void) {
    if let refusal = systemLinkRefusal(for: url) { problem = refusal } else { open(url) }
  }

  /// The person asked again ("Check again"): one more `engine.status`, never a poll.
  public func recheckLogoutBehaviour() { perform { try await self.readLogoutBehaviour() } }

  /// The pairing sheet opens a window for another device at the engine's own computer; on a
  /// machine reached by `ssh` the code is meant to be typed at that machine (contract 22, section 3).
  public var canOpenPairing: Bool { route != .ssh }
}

// The one rule about paths and files (contract 22, section 7): a path an engine sends is a path
// on the engine's machine. Only this computer's own engine's paths are opened or chosen in a file
// dialog here, and only that engine is sent the path of a file of this computer; every other one
// receives a file as its bytes.
extension EngineClient {
  /// A web view, a file of this computer and a program of this computer belong to the local engine
  /// only: on another engine's word the client does none of them.
  public var sharesHostFiles: Bool { route == .local }

  /// How the paths of this engine's workspaces are written: this computer's way for its own, and
  /// for another machine what its `welcome` said. None while it has not said, or said a system
  /// this build does not know: no file reference is then read by a guess.
  public var filePathDialect: FilePathDialect? {
    remote.isRemote ? remote.system.flatMap(FilePathDialect.init(system:)) : .posix
  }

  /// The engine's `path` as a file of this computer, or `nil` when the engine is not its own.
  public func hostFile(_ path: String, isDirectory: Bool = false) -> URL? {
    sharesHostFiles ? URL(fileURLWithPath: path, isDirectory: isDirectory) : nil
  }

  /// Says why a file of this computer did not go into a text of another machine.
  func reportHostFileRefused() {
    problem = "A file of this computer cannot go into a text of another machine."
  }

  #if os(macOS)
    /// Whether `pasteboard` holds a file whose path must not go into this engine's text; the
    /// person is told when it does (`HostFileTextView`).
    func refuseHostFiles(_ pasteboard: NSPasteboard) -> Bool {
      guard !sharesHostFiles,
        pasteboard.canReadObject(
          forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true])
      else { return false }
      reportHostFileRefused()
      return true
    }
  #endif
}

extension Duration {
  var seconds: Double {
    Double(components.seconds) + Double(components.attoseconds) / 1e18
  }
}
