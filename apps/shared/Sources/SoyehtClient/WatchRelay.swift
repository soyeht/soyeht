import Foundation
import Observation
import SoyehtProtocol
import SoyehtVoice
import SoyehtWatchRelay

/// The phone's side of the watch relay (contract 21): it serves the watches that say `hello`,
/// feeds them the avatars' replies, and passes what the person does on the watch to the pane as
/// the phone's own prompt, stop and answer. It owns no connection and no rule of the avatar pane:
/// it reads the pane through the session the pane already has.
@MainActor public final class WatchRelay {
  /// One watch's session (contract 21 section 4).
  struct Peer {
    let watchId: String
    let session: String
    let version: Int
    let codec: String
    var selected: String?
    var outbound = WatchSequencer()
    var inbound: WatchInbound
    var heardAtMs: Int64
    var speech = WatchSpeechFlow()
  }

  let transport: any WatchTransport
  var host: (any WatchRelayHost)?
  var faces: any WatchFaceSource
  var speech: any WatchSpeechSource
  let library: WatchFaceLibrary
  let now: @MainActor () -> Int64
  let sleep: @Sendable (Int) async throws -> Void
  var peers: [String: Peer] = [:]
  var feeds: [String: WatchRelayFeed] = [:]
  /// What each watch showed last, so the next `welcome` starts there.
  var lastSelected = WatchRecent<String>(capacity: ClientPolicy.watchPeersMax * 4)
  var notices: [String: String] = [:]
  /// What the watches' commands that name themselves did, by watch (contract 21 section 4).
  var outcomes: [String: WatchRecent<Task<WatchAck, Never>>] = [:]
  var outcomeScopes: [String] = []
  /// The face transfers that have not ended, by face id (a phone has one watch to send to).
  var transfers: Set<String> = []
  var lastList: WatchWorkspaceList?
  var publishing = false
  var publishAgain = false
  var lastStates: [String: WatchState] = [:]
  var lastEngine: WatchEngineStatus?
  var lastWorkspaces: [WatchRelayWorkspace] = []
  var sweeper: Task<Void, Never>?
  var armed = 0

  /// The app resumes its engine client: a message of a watch arrived and the client may be asleep.
  public var wake: (@MainActor () -> Void)?
  /// The last watch has gone: the app may stop its engine client again if it is in the background.
  public var onIdle: (@MainActor () -> Void)?

  /// Whether a watch is being served.
  public var hasSessions: Bool { !peers.isEmpty }

  init(
    transport: any WatchTransport, host: (any WatchRelayHost)?, faces: any WatchFaceSource,
    speech: any WatchSpeechSource, now: @escaping @MainActor () -> Int64 = WatchRelay.uptimeMs,
    sleep: @escaping @Sendable (Int) async throws -> Void = WatchRelay.pause,
    faceDirectory: URL? = nil
  ) {
    library = faceDirectory.map { WatchFaceLibrary(directory: $0) } ?? WatchFaceLibrary()
    self.transport = transport
    self.host = host
    self.faces = faces
    self.speech = speech
    self.now = now
    self.sleep = sleep
    transport.receive = { [weak self] in await self?.handle($0) }
    transport.onReachabilityChange = { [weak self] in self?.reachabilityChanged() }
    transport.onTransferFinished = { [weak self] in self?.transferFinished($0) }
    // Another watch became the active one, or this one's session ended: what was queued for the
    // old one is gone with it.
    transport.onDeactivate = { [weak self] in self?.transfers = [] }
    // The system's list of transfers is empty until its session is activated.
    transfers = transport.outstandingFaceIds
    transport.onActivate = { [weak self] in
      guard let self else { return }
      self.transfers = self.transport.outstandingFaceIds
    }
    // A watch app installed later is a watch to serve: the list is published to it then.
    transport.onWatchStateChange = { [weak self] in Task { await self?.publishList() } }
    if host != nil { refresh() }
  }

  /// A relay for the client the app has now; `attach` follows a client that is replaced.
  public convenience init(transport: any WatchTransport) {
    self.init(
      transport: transport, host: nil, faces: AvatarVoiceKit.installed.faces,
      speech: KitWatchSpeech())
  }

  /// The client the watches are served from, or nil when the phone is not paired.
  public func attach(_ client: EngineClient?) {
    if let client, let current = host as? AvatarClientHost, current.client === client { return }
    if client == nil, host == nil { return }
    (speech as? KitWatchSpeech)?.client = client
    faces = AvatarVoiceKit.installed.faces
    host = client.map { AvatarClientHost($0) }
    for session in Array(peers.keys) {
      peers[session]?.selected = nil
      if let upTo = peers[session]?.speech.stop(), upTo > 0 {
        Task { _ = await send(.speechStop(WatchSpeechStop(upTo: upTo)), to: session) }
      }
    }
    for workspaceId in Array(feeds.keys) { unfollow(workspaceId) }
    notices.removeAll()
    outcomes.removeAll()
    outcomeScopes.removeAll()
    lastSelected = WatchRecent<String>(capacity: ClientPolicy.watchPeersMax * 4)
    lastStates.removeAll()
    refresh()
  }

  nonisolated static func uptimeMs() -> Int64 {
    Int64(ProcessInfo.processInfo.systemUptime * 1000)
  }

  nonisolated static func pause(_ milliseconds: Int) async throws {
    try await Task.sleep(for: .milliseconds(milliseconds))
  }

  // MARK: What the phone tells the watches

  /// The engine's status, the workspaces and the state of each workspace a watch shows, read
  /// under observation: a change of any of them calls `refresh` again.
  struct Snapshot: Equatable {
    var engine: WatchEngineStatus
    var workspaces: [WatchRelayWorkspace]
    var states: [String: WatchState]
  }

  func snapshot() -> Snapshot {
    let shown = Set(peers.values.compactMap(\.selected))
    return Snapshot(
      engine: host?.engine ?? .unpaired, workspaces: host?.avatarWorkspaces() ?? [],
      states: Dictionary(
        uniqueKeysWithValues: shown.compactMap { id in state(of: id).map { (id, $0) } }))
  }

  /// Reads the snapshot, arms the next change, and tells the watches what is new.
  func refresh() {
    armed += 1
    let mine = armed
    let current = withObservationTracking(
      { snapshot() },
      onChange: { [weak self] in
        Task { @MainActor in
          guard let self, self.armed == mine else { return }
          self.refresh()
        }
      })
    if !notices.isEmpty {
      let open = Set(current.workspaces.map(\.workspaceId))
      notices = notices.filter { open.contains($0.key) }
    }
    refollow()
    for (workspaceId, state) in current.states where lastStates[workspaceId] != state {
      broadcast(.state(state), workspaceId: workspaceId)
    }
    lastStates = current.states
    if current.engine != lastEngine || current.workspaces != lastWorkspaces {
      lastEngine = current.engine
      lastWorkspaces = current.workspaces
      Task { await publishList() }
    }
  }

  func state(of workspaceId: String) -> WatchState? {
    guard let host, let session = host.session(forWorkspace: workspaceId) else { return nil }
    let request = host.permission(of: session.paneId)
    let ask = request.flatMap(Self.ask)
    // A question the watch cannot show in full waits for the phone, and the watch is told so
    // before anything else is.
    let notice = request != nil && ask == nil ? Self.askOnPhone : notices[workspaceId]
    return WatchState(
      workspaceId: workspaceId, working: host.activePrompt(of: session.paneId) != nil,
      notice: notice.map { WatchText.head($0, ClientPolicy.watchNoticeChars) }, ask: ask)
  }

  static let askOnPhone = "A question waits on your iPhone."

  /// The question as the watch can show it in whole, or nil: a person is not asked to approve
  /// what the watch could not show (contract 21 section 9). Everything that says what is asked
  /// (the command, the target, the details, the arguments) goes into the detail, and a question
  /// whose detail does not fit, or that has file changes, stays on the phone.
  static func ask(_ request: PermissionRequest) -> WatchPermissionAsk? {
    let shown = request.presentation
    guard shown.map({ $0.fileChanges.isEmpty && !$0.previewOmitted }) ?? true,
      (1...ClientPolicy.watchAskOptionsMax).contains(request.options.count)
    else { return nil }
    let parts =
      [shown?.command, shown?.targetPath]
      + (shown?.executionDetails ?? [])
      + (shown?.toolArguments ?? []).map { "\($0.name)=\($0.value)" }
      + [request.detail]
    let detail = parts.compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " ")
    let options = request.options.map {
      WatchPermissionOption(optionId: $0.optionId, kind: $0.kind.rawValue, name: $0.name)
    }
    guard WatchText.length(request.title) <= ClientPolicy.watchAskTitleChars,
      WatchText.length(detail) <= ClientPolicy.watchAskDetailChars,
      options.allSatisfy({ WatchText.length($0.name) <= ClientPolicy.watchAskOptionChars })
    else { return nil }
    return WatchPermissionAsk(
      requestId: request.requestId, title: request.title, detail: detail, options: options)
  }

  /// The workspaces with an avatar, cut to what the watch takes before anything is made of them
  /// (a face bundle is hashed only for a workspace that is listed).
  func makeList() async -> WatchWorkspaceList {
    let all = (host?.avatarWorkspaces() ?? []).filter {
      WatchText.length($0.workspaceId) <= ClientPolicy.watchIdChars
        && WatchText.length($0.avatarId) <= ClientPolicy.watchIdChars
    }
    var entries: [WatchWorkspace] = []
    for workspace in all.prefix(ClientPolicy.watchWorkspacesMax) {
      let face =
        if let folder = faces.faceFolder(for: workspace.avatarId) {
          await library.entry(avatarId: workspace.avatarId, folder: folder)
        } else {
          nil as WatchFaceLibrary.Entry?
        }
      entries.append(
        WatchWorkspace(
          workspaceId: workspace.workspaceId,
          name: WatchText.head(workspace.name, ClientPolicy.watchNameChars),
          avatarId: workspace.avatarId, faceId: face?.faceId, faceBytes: face?.bytes))
    }
    await library.keep(avatars: Set(entries.map(\.avatarId)))
    return fitted(
      WatchWorkspaceList(
        engine: host?.engine ?? .unpaired, workspaces: entries,
        more: all.count > entries.count ? true : nil))
  }

  /// The list as it fits in one message: the names are bounded, but a long list of long ids may
  /// not, and then it loses its tail and says that there is more.
  private func fitted(_ list: WatchWorkspaceList) -> WatchWorkspaceList {
    var list = list
    while !list.workspaces.isEmpty {
      do {
        _ = try WatchMessage.workspaces(list).envelope(session: WatchEnvelope.contextSession)
        return list
      } catch WatchRelayError.tooLarge {
        list.workspaces.removeLast()
        list.more = true
      } catch {
        return list
      }
    }
    return list
  }

  /// The welcome as it fits in one message: it carries the list, a state with a question and the
  /// reply's text, and when all of them are too much the list gives way first, then the reply.
  /// The selected workspace stays in the list: the phone follows it and the watch shows it.
  func fitted(_ welcome: WatchWelcome, session: String = WatchEnvelope.contextSession)
    -> WatchWelcome
  {
    var welcome = welcome
    while true {
      do {
        _ = try WatchMessage.welcome(welcome).envelope(session: session)
        return welcome
      } catch WatchRelayError.tooLarge {
        if let last = welcome.workspaces.lastIndex(where: { $0.workspaceId != welcome.selected }) {
          welcome.workspaces.remove(at: last)
          welcome.more = true
        } else if welcome.reply != nil {
          welcome.reply = nil
        } else {
          return welcome
        }
      } catch {
        return welcome
      }
    }
  }

  /// The list goes to the application context and to every watch being served, one publication
  /// at a time: one asked for while another is made is made after it, from what is then true.
  func publishList() async {
    guard transport.hasWatchApp else { return }
    if publishing {
      publishAgain = true
      return
    }
    publishing = true
    repeat {
      publishAgain = false
      let list = await makeList()
      guard list != lastList else { continue }
      lastList = list
      do {
        transport.publish(
          try WatchMessage.workspaces(list).envelope(session: WatchEnvelope.contextSession))
      } catch {
        WatchLog.failure("watch_context_failed", error)
      }
      for session in peers.keys { Task { _ = await send(.workspaces(list), to: session) } }
    } while publishAgain
    publishing = false
  }

  func broadcast(_ message: WatchMessage, workspaceId: String) {
    for (session, peer) in peers where peer.selected == workspaceId {
      Task { _ = await send(message, to: session) }
    }
  }

  /// Sends to a watch, numbering the messages whose latest word wins. False when it did not go.
  @discardableResult
  func send(_ message: WatchMessage, to session: String) async -> Bool {
    guard transport.isReachable, var peer = peers[session] else { return false }
    let sequence = message.orderKey != nil ? peer.outbound.next() : nil
    peers[session] = peer
    do {
      let envelope = try message.envelope(
        version: peer.version, session: session, sequence: sequence)
      _ = try await transport.send(envelope)
      return true
    } catch {
      WatchLog.failure("watch_send_failed", error)
      return false
    }
  }

  /// The watch's app became reachable again: it is told what is true now, since what was said while
  /// it was away did not reach it.
  func reachabilityChanged() {
    guard transport.isReachable else { return }
    for (session, peer) in peers {
      guard let workspaceId = peer.selected else { continue }
      if let state = state(of: workspaceId) {
        Task { _ = await send(.state(state), to: session) }
      }
      if let latest = feeds[workspaceId]?.latest {
        Task { _ = await send(.reply(latest), to: session) }
      }
    }
  }

  func transferFinished(_ file: URL) {
    let faceId = file.deletingPathExtension().lastPathComponent
    transfers.remove(faceId)
  }
}
