import Foundation
import SoyehtProtocol
import SoyehtVoice
import SoyehtWatchRelay

/// What the phone does with each message of a watch (contract 21 section 5).
extension WatchRelay {
  /// The reply to a message of the watch.
  func handle(_ envelope: WatchEnvelope) async -> WatchEnvelope? {
    let message: WatchMessage
    do {
      message = try WatchMessage(envelope: envelope)
    } catch WatchRelayError.unsupportedVersion {
      return ack(
        WatchAck(
          ok: false, code: WatchAck.Code.unsupportedVersion,
          versions: Array(WatchVersion.ours)), to: envelope)
    } catch WatchRelayError.unknownKind {
      return ack(.refused(WatchAck.Code.unknownKind), to: envelope)
    } catch {
      return ack(.refused(WatchAck.Code.malformed), to: envelope)
    }
    if case .hello(let hello) = message { return await begin(hello, envelope) }
    let session = envelope.session
    guard peers[session] != nil else {
      return ack(.refused(WatchAck.Code.helloNeeded), to: envelope)
    }
    peers[session]?.heardAtMs = now()
    guard peers[session]?.inbound.admit(envelope, message) == true else {
      return ack(.accepted, to: envelope)  // a late one of a kind whose latest word has won
    }
    switch message {
    case .select(let value): return await select(value.workspaceId, session, envelope)
    case .prompt(let value): return await prompt(value, session, envelope)
    case .stop(let value): return stop(value.workspaceId, envelope)
    case .permissionAnswer(let value): return await answer(value, envelope)
    case .faceRequest(let value): return await requestFace(value.faceId, session, envelope)
    case .speechPlayed(let value):
      peers[session]?.speech.played(value.n)
      pump(session)
      return ack(.accepted, to: envelope)
    case .bye:
      end(session)
      return ack(.accepted, to: envelope)
    default: return ack(.accepted, to: envelope)  // ping, and the kinds only the phone sends
    }
  }

  func ack(_ ack: WatchAck, to envelope: WatchEnvelope) -> WatchEnvelope? {
    reply(.ack(ack), to: envelope)
  }

  private func reply(_ message: WatchMessage, to envelope: WatchEnvelope) -> WatchEnvelope? {
    let version = peers[envelope.session]?.version ?? ClientPolicy.watchVersion
    var sequence: Int?
    if message.isLatestWins { sequence = peers[envelope.session]?.outbound.next() }
    do {
      return try message.envelope(version: version, session: envelope.session, sequence: sequence)
    } catch {
      ClientDiagnostics.reportOnce("watch_reply_failed", key: envelope.kind, error: error)
      return nil
    }
  }

  // MARK: Sessions

  private func begin(_ hello: WatchHello, _ envelope: WatchEnvelope) async -> WatchEnvelope? {
    guard let theirs = WatchVersion.range(minimum: hello.minVersion, maximum: hello.version),
      let agreed = WatchVersion.agreed(WatchVersion.ours, theirs)
    else {
      return ack(
        WatchAck(
          ok: false, code: WatchAck.Code.unsupportedVersion, versions: Array(WatchVersion.ours)),
        to: envelope)
    }
    guard let codec = hello.codecs.first(where: WatchCodec.supported.contains) else {
      return ack(.refused(WatchAck.Code.refused), to: envelope)
    }
    for (session, peer) in peers where peer.watchId == hello.watchId { end(session) }
    if peers.count >= ClientPolicy.watchPeersMax,
      let oldest = peers.min(by: { $0.value.heardAtMs < $1.value.heardAtMs })?.key
    {
      end(oldest)
    }
    let list = await makeList()
    let selected = [lastSelected[hello.watchId], list.workspaces.first?.workspaceId]
      .compactMap { $0 }.first { id in list.workspaces.contains { $0.workspaceId == id } }
    peers[envelope.session] = Peer(
      watchId: hello.watchId, session: envelope.session, version: agreed, codec: codec,
      selected: selected, inbound: WatchInbound(session: envelope.session), heardAtMs: now())
    if let selected { follow(selected) }
    transport.keepAwake(true)
    watchIdle()
    refresh()
    return reply(
      .welcome(
        WatchWelcome(
          version: agreed, codec: codec, engine: list.engine, workspaces: list.workspaces,
          selected: selected, state: selected.flatMap(state(of:)))), to: envelope)
  }

  func end(_ session: String) {
    guard let peer = peers.removeValue(forKey: session) else { return }
    if let selected = peer.selected, !peers.values.contains(where: { $0.selected == selected }) {
      unfollow(selected)
    }
    if peers.isEmpty {
      transport.keepAwake(false)
      sweeper?.cancel()
      sweeper = nil
    }
  }

  /// The sessions that have said nothing for `watchIdleMs` are over (contract 21 section 11).
  func sweep() {
    for (session, peer) in peers where now() - peer.heardAtMs >= ClientPolicy.watchIdleMs {
      end(session)
    }
  }

  private func watchIdle() {
    guard sweeper == nil else { return }
    sweeper = Task { [weak self, sleep] in
      while true {
        do { try await sleep(ClientPolicy.watchKeepAliveMs) } catch { return }
        guard let self, !self.peers.isEmpty else { return }
        self.sweep()
        if self.peers.isEmpty { return }
      }
    }
  }

  // MARK: Commands

  private func select(_ workspaceId: String, _ session: String, _ envelope: WatchEnvelope)
    async -> WatchEnvelope?
  {
    guard host?.avatarWorkspaces().contains(where: { $0.workspaceId == workspaceId }) == true else {
      return unknown(envelope)
    }
    let before = peers[session]?.selected
    peers[session]?.selected = workspaceId
    if let watchId = peers[session]?.watchId { lastSelected[watchId] = workspaceId }
    if before != workspaceId {
      if let before, !peers.values.contains(where: { $0.selected == before }) { unfollow(before) }
      follow(workspaceId)
      refresh()
    }
    return state(of: workspaceId).flatMap { reply(.state($0), to: envelope) } ?? unknown(envelope)
  }

  private func unknown(_ envelope: WatchEnvelope) -> WatchEnvelope? {
    ack(.refused(WatchAck.Code.unknownWorkspace), to: envelope)
  }

  /// The host and the pane of the avatar of a workspace, when the phone has one.
  private func target(of workspaceId: String) -> (any WatchRelayHost, String)? {
    host?.session(forWorkspace: workspaceId).flatMap { session in host.map { ($0, session.paneId) }
    }
  }

  private func prompt(_ value: WatchPrompt, _ session: String, _ envelope: WatchEnvelope) async
    -> WatchEnvelope?
  {
    guard let (host, pane) = target(of: value.workspaceId) else { return unknown(envelope) }
    guard host.engine == .online else {
      return ack(.refused(WatchAck.Code.engineOffline), to: envelope)
    }
    // A prompt the phone has taken is not sent again when the watch repeats it.
    guard peers[session]?.prompts.insert(value.key) == true else {
      return ack(.accepted, to: envelope)
    }
    do {
      try await host.submit(value.text, to: pane)
      notices[value.workspaceId] = nil
      return ack(.accepted, to: envelope)
    } catch {
      peers[session]?.prompts.remove(value.key)
      notices[value.workspaceId] = error.localizedDescription
      refresh()
      return ack(.refused(WatchAck.Code.refused), to: envelope)
    }
  }

  private func stop(_ workspaceId: String, _ envelope: WatchEnvelope) -> WatchEnvelope? {
    guard let (host, pane) = target(of: workspaceId) else { return unknown(envelope) }
    feeds[workspaceId]?.stop()
    host.cancelTurn(in: pane)
    for (id, peer) in peers where peer.selected == workspaceId {
      guard let upTo = peers[id]?.speech.stop(), upTo > 0 else { continue }
      Task { _ = await send(.speechStop(WatchSpeechStop(upTo: upTo)), to: id) }
    }
    return ack(.accepted, to: envelope)
  }

  private func answer(_ value: WatchPermissionAnswer, _ envelope: WatchEnvelope) async
    -> WatchEnvelope?
  {
    guard let (host, pane) = target(of: value.workspaceId) else { return unknown(envelope) }
    guard let request = host.permission(of: pane), request.requestId == value.requestId,
      request.options.contains(where: { $0.optionId == value.optionId })
    else { return ack(.refused(WatchAck.Code.unknownRequest), to: envelope) }
    do {
      try await host.answerPermission(
        paneId: pane, requestId: value.requestId, optionId: value.optionId)
      return ack(.accepted, to: envelope)
    } catch {
      return ack(.refused(WatchAck.Code.refused), to: envelope)
    }
  }

  private func requestFace(_ faceId: String, _ session: String, _ envelope: WatchEnvelope) async
    -> WatchEnvelope?
  {
    guard let face = await library.entry(faceId: faceId),
      let avatarId = lastList?.workspaces.first(where: { $0.faceId == faceId })?.avatarId
    else { return ack(.refused(WatchAck.Code.noFace), to: envelope) }
    // A request for a face already queued adds nothing, until the wait for it is long over.
    let asked = faceRequests[faceId]
    if asked == nil || now() - (asked ?? 0) >= ClientPolicy.watchIdleMs {
      faceRequests[faceId] = now()
      do {
        transport.transfer(
          file: face.url,
          try WatchMessage.face(WatchFace(faceId: faceId, avatarId: avatarId, bytes: face.bytes))
            .envelope(
              version: peers[session]?.version ?? ClientPolicy.watchVersion, session: session))
      } catch {
        ClientDiagnostics.reportOnce("watch_face_failed", key: faceId, error: error)
        return ack(.refused(WatchAck.Code.refused), to: envelope)
      }
    }
    return ack(.accepted, to: envelope)
  }

  // MARK: The avatars the watches show

  /// The replies of a workspace are followed while a watch shows it.
  private func follow(_ workspaceId: String) {
    guard feeds[workspaceId] == nil, let host, let session = host.session(forWorkspace: workspaceId)
    else { return }
    let feed = WatchRelayFeed(
      workspaceId: workspaceId, session: session,
      transcript: { host.transcript(of: session.paneId) },
      activePrompt: { host.activePrompt(of: session.paneId) }, now: now, sleep: sleep)
    feed.onText = { [weak self] in self?.broadcast(.reply($0), workspaceId: workspaceId) }
    feed.onSentence = { [weak self] in self?.say($0) }
    feeds[workspaceId] = feed
  }

  private func unfollow(_ workspaceId: String) {
    feeds.removeValue(forKey: workspaceId)?.close()
  }

  /// A sentence goes to the watch that sent the latest message of those that show the workspace.
  private func say(_ sentence: WatchSpeechFlow.Pending) {
    let speaker = peers.filter { $0.value.selected == sentence.workspaceId }
      .max { $0.value.heardAtMs < $1.value.heardAtMs }?.key
    guard let speaker else { return }
    peers[speaker]?.speech.enqueue(sentence)
    pump(speaker)
  }
}
