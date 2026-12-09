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
    var prompts = WatchRecentKeys()
    var heardAtMs: Int
    var speech = WatchSpeechFlow()
  }

  let transport: any WatchTransport
  var host: (any WatchRelayHost)?
  var faces: any WatchFaceSource
  var speech: any WatchSpeechSource
  let library = WatchFaceLibrary()
  let now: @MainActor () -> Int
  let sleep: @Sendable (Int) async throws -> Void
  var peers: [String: Peer] = [:]
  var feeds: [String: WatchRelayFeed] = [:]
  /// What each watch showed last, so the next `welcome` starts there.
  var lastSelected: [String: String] = [:]
  var notices: [String: String] = [:]
  var faceRequests: [String: Int] = [:]
  var lastList: WatchWorkspaceList?
  var lastStates: [String: WatchState] = [:]
  var lastEngine: WatchEngineStatus?
  var lastWorkspaces: [WatchRelayWorkspace] = []
  var sweeper: Task<Void, Never>?
  var armed = 0

  init(
    transport: any WatchTransport, host: (any WatchRelayHost)?, faces: any WatchFaceSource,
    speech: any WatchSpeechSource, now: @escaping @MainActor () -> Int = WatchRelay.uptimeMs,
    sleep: @escaping @Sendable (Int) async throws -> Void = WatchRelay.pause
  ) {
    self.transport = transport
    self.host = host
    self.faces = faces
    self.speech = speech
    self.now = now
    self.sleep = sleep
    transport.receive = { [weak self] in await self?.handle($0) }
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
    (speech as? KitWatchSpeech)?.client = client
    faces = AvatarVoiceKit.installed.faces
    host = client.map { AvatarClientHost($0) }
    for session in Array(peers.keys) where host == nil { end(session) }
    armed += 1
    refresh()
  }

  nonisolated static func uptimeMs() -> Int { Int(ProcessInfo.processInfo.systemUptime * 1000) }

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
    // A question the watch cannot show in full waits for the phone, and the watch is told so.
    let notice = notices[workspaceId] ?? (request != nil && ask == nil ? Self.askOnPhone : nil)
    return WatchState(
      workspaceId: workspaceId, working: host.activePrompt(of: session.paneId) != nil,
      notice: notice.map { WatchText.head($0, ClientPolicy.watchNoticeChars) }, ask: ask)
  }

  static let askOnPhone = "A question waits on your iPhone."

  /// The question as the watch can show it in whole, or nil: a person is not asked to approve
  /// what the watch could not show (contract 21 section 9).
  static func ask(_ request: PermissionRequest) -> WatchPermissionAsk? {
    let shown = request.presentation
    guard shown.map({ $0.fileChanges.isEmpty && !$0.previewOmitted }) ?? true,
      (1...ClientPolicy.watchAskOptionsMax).contains(request.options.count)
    else { return nil }
    let detail = [shown?.command, request.detail].compactMap { $0 }.filter { !$0.isEmpty }
      .joined(separator: " ")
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

  func makeList() async -> WatchWorkspaceList {
    var entries: [WatchWorkspace] = []
    for workspace in (host?.avatarWorkspaces() ?? [])
    where WatchText.length(workspace.workspaceId) <= ClientPolicy.watchIdChars
      && WatchText.length(workspace.avatarId) <= ClientPolicy.watchIdChars
    {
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
    return WatchWorkspaceList(
      engine: host?.engine ?? .unpaired,
      workspaces: Array(entries.prefix(ClientPolicy.watchWorkspacesMax)))
  }

  /// The list goes to the application context and to every watch being served.
  func publishList() async {
    let list = await makeList()
    guard list != lastList else { return }
    lastList = list
    do {
      transport.publish(try WatchMessage.workspaces(list).envelope(session: Self.contextSession))
    } catch {
      ClientDiagnostics.reportOnce("watch_context_failed", key: "list", error: error)
    }
    for session in peers.keys { Task { _ = await send(.workspaces(list), to: session) } }
  }

  static let contextSession = "context"

  func broadcast(_ message: WatchMessage, workspaceId: String) {
    for (session, peer) in peers where peer.selected == workspaceId {
      Task { _ = await send(message, to: session) }
    }
  }

  /// Sends to a watch, numbering the messages whose latest word wins. False when it did not go.
  @discardableResult
  func send(_ message: WatchMessage, to session: String) async -> Bool {
    guard transport.isReachable, var peer = peers[session] else { return false }
    let sequence = message.isLatestWins ? peer.outbound.next() : nil
    peers[session] = peer
    do {
      let envelope = try message.envelope(
        version: peer.version, session: session, sequence: sequence)
      _ = try await transport.send(envelope)
      return true
    } catch {
      ClientDiagnostics.reportOnce("watch_send_failed", key: session, error: error)
      return false
    }
  }
}
