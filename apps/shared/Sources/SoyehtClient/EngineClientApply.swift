import Foundation
import SoyehtProtocol

extension EngineClient {
  /// Applies what the reader queued, in order, giving the window a turn every
  /// `ClientPolicy.applyBudgetMs`; what is not applied when the connection ends fails its requests.
  func apply(_ queue: IncomingQueue, from wire: Wire) async {
    let budget = Duration.milliseconds(ClientPolicy.applyBudgetMs)
    let clock = ContinuousClock()
    while true {
      let batch = await queue.next()
      if batch.isEmpty {
        // The queue ended because the backlog passed its limit: say so, and resynchronize.
        if let error = queue.failure, self.wire === wire {
          connectionText = error.localizedDescription
          disconnect()
        }
        return
      }
      var sliceStart = clock.now
      for (index, item) in batch.enumerated() {
        guard self.wire === wire else {
          Self.abandon(batch[index...])
          return
        }
        do {
          try receive(item)
        } catch {
          connectionText = error.localizedDescription
          disconnect()
          Self.abandon(batch[(index + 1)...])
          return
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
        deliverTerminalOutput(to: delivery.paneId, bytes: delivery.bytes, reset: false)
      }
    case .other: break
    }
  }

  /// Applies the answer to `request`, which the reader took out of `pending`, and resumes its
  /// caller.
  private func complete(_ request: PendingRequests.Entry, with message: JsonValue) throws {
    if message["error"] != .null {
      request.continuation.resume(throwing: ClientFailure.remote(error: message))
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

  /// A web view, a file of this computer and a program of this computer belong to the local engine
  /// only (contract 22, section 7): on another engine's word the client does none of them.
  public var sharesHostFiles: Bool { route == .local }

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

  /// A `hello` that an engine of another version refuses ends an `ssh` route with the reason
  /// `version`, which waits for the person (contract 22, section 4.5): it would be refused again.
  func routeFailure(_ error: Error) -> Error {
    guard route == .ssh, case ClientFailure.remote(let kind, _, _) = error,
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

  /// "Try again": dials a route that stopped for a reason of its own, once.
  public func retry() {
    guard routeProblem != nil else { return }
    routeProblem = nil
    lifecycle?.cancel()
    lifecycle = nil
    start()
  }

  /// The client's system woke, or says that its network path changed (contract 22, section 8):
  /// a route that is waiting is dialled at once, and one that is live is asked one cheap request
  /// and ended, then dialled at once, when it does not answer.
  public func systemWoke() { systemWoke(probe: ReconnectBackoff.liveProbe.deadline) }

  func systemWoke(probe: Duration) {
    guard lifecycle != nil, routeProblem == nil else { return }
    guard connected else {
      wakeRequested = true
      return
    }
    let revision = connectionRevision
    Task { [weak self] in
      guard let self else { return }
      do {
        _ = try await self.request(
          ReconnectBackoff.liveProbe.method, .object([:]), timeoutSeconds: probe.seconds,
          lane: .priority)
      } catch ClientFailure.requestTimeout {
        // Only an answer that does not come ends the line; an error the engine sent is an answer.
        guard self.connected, self.connectionRevision == revision else { return }
        self.wakeRequested = true
        self.wire?.close()
      } catch {
        // The engine answered, with an error or a lost line the connection loop already handles:
        // the line is not silent, so there is nothing to end.
      }
    }
  }

  /// Waits `wait` before the next dial, in slices so that a wake ends it at once. `true` when it
  /// was woken, which starts the waits over.
  func rest(for wait: Duration) async throws -> Bool {
    let slice = Duration.milliseconds(50)
    var left = wait
    while left > .zero {
      if wakeRequested {
        wakeRequested = false
        return true
      }
      try await Task.sleep(for: min(slice, left))
      left -= slice
    }
    return false
  }
}

extension Duration {
  fileprivate var seconds: Double {
    Double(components.seconds) + Double(components.attoseconds) / 1e18
  }
}
