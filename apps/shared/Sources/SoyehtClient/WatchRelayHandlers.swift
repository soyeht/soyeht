import Foundation
import SoyehtProtocol
import SoyehtVoice
import SoyehtWatchRelay

/// What the phone does with each message of a watch (contract 21 section 5).
extension WatchRelay {
  /// The reply to a message of the watch.
  func handle(_ envelope: WatchEnvelope) async -> WatchEnvelope? {
    // The phone's engine client may be asleep (the app is in the background and a watch woke
    // it): it is resumed, and the background time of the app is asked for again.
    wake?()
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
    transport.keepAwake(true)
    peers[session]?.heardAtMs = now()
    guard peers[session]?.inbound.admit(envelope, message) == true else {
      return ack(.accepted, to: envelope)  // a late one of a kind whose latest word has won
    }
    switch message {
    case .select(let value): return await select(value.workspaceId, session, envelope)
    case .prompt(let value): return await prompt(value, session, envelope)
    case .stop(let value): return stop(value.workspaceId, envelope)
    case .permissionAnswer(let value): return await answer(value, session, envelope)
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
    if message.orderKey != nil { sequence = peers[envelope.session]?.outbound.next() }
    do {
      return try message.envelope(version: version, session: envelope.session, sequence: sequence)
    } catch {
      WatchLog.failure("watch_reply_failed", error)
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
    let selected = [lastSelected.value(for: hello.watchId), list.workspaces.first?.workspaceId]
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
        fitted(
          WatchWelcome(
            version: agreed, codec: codec, engine: list.engine, workspaces: list.workspaces,
            selected: selected, state: selected.flatMap(state(of:)),
            reply: selected.flatMap { feeds[$0]?.latest }, more: list.more),
          session: envelope.session)), to: envelope)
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
      onIdle?()
    }
  }

  /// The sessions that have said nothing for `watchIdleMs` are over (contract 21 section 11).
  func sweep() {
    for (session, peer) in peers
    where now() - peer.heardAtMs >= Int64(ClientPolicy.watchIdleMs) {
      end(session)
    }
  }

  func watchIdle() {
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
    if let watchId = peers[session]?.watchId { lastSelected.store(workspaceId, for: watchId) }
    if before != workspaceId {
      // What was waiting to be said for the workspace left is not said for the one shown now.
      if let upTo = peers[session]?.speech.stop(), upTo > 0 {
        Task { _ = await send(.speechStop(WatchSpeechStop(upTo: upTo)), to: session) }
      }
      if let before, !peers.values.contains(where: { $0.selected == before }) { unfollow(before) }
      follow(workspaceId)
      refresh()
    }
    // The workspace now shown has a reply of its own: its text is told after the answer.
    if let latest = feeds[workspaceId]?.latest {
      Task { _ = await send(.reply(latest), to: session) }
    }
    return state(of: workspaceId).flatMap { reply(.state($0), to: envelope) } ?? unknown(envelope)
  }

  private func unknown(_ envelope: WatchEnvelope) -> WatchEnvelope? {
    ack(.refused(WatchAck.Code.unknownWorkspace), to: envelope)
  }

  /// The host and the conversation with the avatar of a workspace, when the phone has one.
  private func target(of workspaceId: String) -> (any WatchRelayHost, AvatarPaneSession)? {
    host?.session(forWorkspace: workspaceId).flatMap { avatar in host.map { ($0, avatar) } }
  }

  /// Runs a command that names a workspace for a watch that is being served, when the phone has
  /// that workspace's avatar and reaches the engine; else it is refused.
  private func gated(
    _ workspaceId: String, _ session: String, _ envelope: WatchEnvelope,
    _ command: @MainActor (any WatchRelayHost, AvatarPaneSession, String) async -> WatchEnvelope?
  ) async -> WatchEnvelope? {
    guard let (host, avatar) = target(of: workspaceId), let watchId = peers[session]?.watchId else {
      return unknown(envelope)
    }
    guard host.engine == .online else {
      return ack(.refused(WatchAck.Code.engineOffline), to: envelope)
    }
    return await command(host, avatar, watchId)
  }

  /// Does `work` once for a key of a watch: a repeat of it, while it runs or after it succeeded,
  /// gets the same answer; one that failed is tried again by its repeat.
  private func once(
    _ scope: String, _ key: String, _ work: @escaping @MainActor () async -> WatchAck
  ) async -> WatchAck {
    if let running = outcomes[scope]?.value(for: key) { return await running.value }
    let task = Task { await work() }
    if outcomes[scope] == nil {
      outcomeScopes.append(scope)
      if outcomeScopes.count > ClientPolicy.watchPeersMax * 2 {
        outcomes[outcomeScopes.removeFirst()] = nil
      }
    }
    outcomes[scope, default: WatchRecent()].store(task, for: key)
    let result = await task.value
    if !result.ok { outcomes[scope]?.remove(key) }
    return result
  }

  private func prompt(_ value: WatchPrompt, _ session: String, _ envelope: WatchEnvelope) async
    -> WatchEnvelope?
  {
    await gated(value.workspaceId, session, envelope) { _, avatar, watchId in
      // A prompt the phone has taken is not sent again when the watch repeats it, even in a new
      // session of the same watch.
      let result = await once(watchId + "/prompt", value.key) { [self] in
        // Replying stops any earlier answer still being read aloud, without cancelling the turn.
        stopSpeech(for: value.workspaceId)
        do {
          try await avatar.submit(value.text).value
          notices[value.workspaceId] = nil
          return .accepted
        } catch {
          notices[value.workspaceId] = error.localizedDescription
          refresh()
          return .refused(WatchAck.Code.refused)
        }
      }
      return ack(result, to: envelope)
    }
  }

  private func stopSpeech(for workspaceId: String) {
    feeds[workspaceId]?.stop()
    for (id, peer) in peers where peer.selected == workspaceId {
      guard let upTo = peers[id]?.speech.stop(), upTo > 0 else { continue }
      Task { _ = await send(.speechStop(WatchSpeechStop(upTo: upTo)), to: id) }
    }
  }

  private func stop(_ workspaceId: String, _ envelope: WatchEnvelope) -> WatchEnvelope? {
    guard let (_, avatar) = target(of: workspaceId) else { return unknown(envelope) }
    avatar.stopTurn()
    stopSpeech(for: workspaceId)
    return ack(.accepted, to: envelope)
  }

  private func answer(_ value: WatchPermissionAnswer, _ session: String, _ envelope: WatchEnvelope)
    async -> WatchEnvelope?
  {
    await gated(value.workspaceId, session, envelope) { host, avatar, watchId in
      let pane = avatar.paneId
      let result = await once(watchId + "/answer", value.requestId) { [self] in
        // Only a question the watch was sent (and could show in full) is answered from it.
        guard let request = host.permission(of: pane), request.requestId == value.requestId,
          Self.ask(request) != nil,
          request.options.contains(where: { $0.optionId == value.optionId })
        else { return .refused(WatchAck.Code.unknownRequest) }
        do {
          try await host.answerPermission(
            paneId: pane, requestId: value.requestId, optionId: value.optionId)
          notices[value.workspaceId] = nil
          return .accepted
        } catch {
          WatchLog.failure("watch_answer_failed", error)
          notices[value.workspaceId] = error.localizedDescription
          refresh()
          return .refused(WatchAck.Code.refused)
        }
      }
      return ack(result, to: envelope)
    }
  }

  private func requestFace(_ faceId: String, _ session: String, _ envelope: WatchEnvelope) async
    -> WatchEnvelope?
  {
    guard let face = await library.entry(faceId: faceId) else {
      return ack(.refused(WatchAck.Code.noFace), to: envelope)
    }
    // A request for a face whose transfer has not ended adds nothing.
    if transfers.insert(faceId).inserted {
      do {
        transport.transfer(
          file: face.url,
          try WatchMessage.face(
            WatchFace(faceId: faceId, avatarId: face.avatarId, bytes: face.bytes)
          )
          .envelope(
            version: peers[session]?.version ?? ClientPolicy.watchVersion, session: session))
      } catch {
        transfers.remove(faceId)
        WatchLog.failure("watch_face_failed", error)
        return ack(.refused(WatchAck.Code.refused), to: envelope)
      }
    }
    return ack(.accepted, to: envelope)
  }

  // MARK: The avatars the watches show

  /// The replies of a workspace are followed while a watch shows it.
  func follow(_ workspaceId: String) {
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

  func unfollow(_ workspaceId: String) {
    feeds.removeValue(forKey: workspaceId)?.close()
  }

  /// A pane that was closed or given another avatar has another conversation; the feeds that
  /// read the old one follow the new.
  func refollow() {
    for (workspaceId, feed) in feeds where host?.session(forWorkspace: workspaceId) !== feed.session
    {
      unfollow(workspaceId)
    }
    for workspaceId in Set(peers.values.compactMap(\.selected)) { follow(workspaceId) }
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
