import Foundation
import Observation
import SoyehtProtocol

/// The watch app's side of the relay (contract 21): it asks the phone for a session, keeps what
/// the phone says (the workspaces, what the agent is doing, the reply's text, a question), plays
/// the sentences it is sent in order, and sends the person's words, stop and answers back. The
/// views only read it and call it; it owns no rule of the avatar.
@MainActor @Observable
public final class WatchCompanion {
  // MARK: What the views show

  public private(set) var workspaces: [WatchWorkspace] = []
  public private(set) var engine = WatchEngineStatus.online
  public private(set) var selected: String?
  public private(set) var connection = WatchConnection.connecting
  /// The agent of the selected workspace works.
  public private(set) var working = false
  /// A failure in words from the phone, or what the watch itself could not do.
  public private(set) var notice: String?
  /// The question the agent waits on, when the watch can show all of it.
  public private(set) var ask: WatchPermissionAsk?
  /// The latest reply's text, as the voice would say it (its end when it is long).
  public private(set) var replyText = ""
  /// What the person typed that did not get to the agent, kept to be sent again.
  public private(set) var unsent: String?
  /// The folder of the selected workspace's face package, once the watch has it.
  public private(set) var faceFolder: URL?
  /// Why the selected workspace's face could not be installed, when a retry did not clear it.
  public private(set) var faceNotice: String?
  /// The text input is open (the view says so).
  public var inputOpen = false {
    didSet {
      if inputOpen, !oldValue { stopForReply() }
    }
  }

  /// The face's state.
  public var mood: WatchMood {
    WatchWording.mood(inputOpen: inputOpen, speaking: speaking, working: working)
  }

  /// Whether the face is held still, and the line that says why.
  public var statusLine: String? {
    WatchWording.line(connection: connection, engine: engine)
  }

  public var isStill: Bool { statusLine != nil }

  /// The voice's own word timings of the sentence that plays now, of the kinds this watch knows.
  public private(set) var timings: [WatchTiming] = []

  /// The text of the sentence that plays now.
  public private(set) var speakingText: String?

  /// What the face hears of the sentence that plays: where the sound is and how loud it is; nil
  /// while nothing plays. Read at every frame.
  public func voiceHeard() -> (position: Double, level: Float)? {
    queue.playingText == nil ? nil : (player.position, player.level)
  }

  /// A sentence plays or waits to: the mouth speaks.
  public var speaking: Bool { speakingFlag }
  private var speakingFlag = false

  // MARK: Parts

  @ObservationIgnored private let link: any WatchPhoneLink
  @ObservationIgnored private let player: any WatchSpeechPlayer
  @ObservationIgnored private let installer: WatchFaceInstaller
  @ObservationIgnored private let watchId: String
  @ObservationIgnored private let memory: any WatchSelectionMemory
  @ObservationIgnored private let now: @MainActor () -> Int64
  @ObservationIgnored private let sleep: @Sendable (Int) async throws -> Void
  @ObservationIgnored private var session: String?
  @ObservationIgnored private var version = ClientPolicy.watchVersion
  @ObservationIgnored private var outbound = WatchSequencer()
  @ObservationIgnored private var inbound = WatchInbound()
  /// What the phone said in a session whose welcome has not arrived: applied after it.
  @ObservationIgnored private var pendingInbound: [(WatchEnvelope, WatchMessage)] = []
  @ObservationIgnored private var queue = WatchPlaybackQueue()
  @ObservationIgnored private var assembler = WatchSpeechAssembler()
  @ObservationIgnored private var active = false
  @ObservationIgnored private var connecting: Task<Void, Never>?
  @ObservationIgnored private var keepAlive: Task<Void, Never>?
  @ObservationIgnored private var ticking: Task<Void, Never>?
  @ObservationIgnored private var unsentKey: String?
  /// The workspace shown (picked by the person or by the watch) was not yet told to the phone.
  @ObservationIgnored private var selectUnconfirmed = false
  @ObservationIgnored private var confirmingPick = false
  /// Counts the sessions whose sentences were played.
  @ObservationIgnored private var playback = 0
  /// The workspace the unsent text was typed for; nil when there was none to type it for.
  @ObservationIgnored private var unsentWorkspace: String?
  @ObservationIgnored private var sentenceTimings: [Int: [WatchTiming]] = [:]
  @ObservationIgnored private var faceAvatarId: String?
  @ObservationIgnored private var faceIds: [String: URL] = [:]
  @ObservationIgnored private var requestedFaces: [String: Int64] = [:]
  @ObservationIgnored private var retriedFaces: Set<String> = []
  @ObservationIgnored private var faceInstallTask: Task<Void, Never>?

  public init(
    link: any WatchPhoneLink, player: any WatchSpeechPlayer, installer: WatchFaceInstaller,
    watchId: String, memory: any WatchSelectionMemory = WatchTransientSelection(),
    now: @escaping @MainActor () -> Int64 = WatchCompanion.uptimeMs,
    sleep: @escaping @Sendable (Int) async throws -> Void = WatchCompanion.pause
  ) {
    self.link = link
    self.player = player
    self.installer = installer
    self.watchId = watchId
    self.memory = memory
    self.now = now
    self.sleep = sleep
    link.receive = { [weak self] in self?.receive($0) }
    link.onContext = { [weak self] in self?.receiveContext($0) }
    link.onFile = { [weak self] url, envelope in self?.receiveFile(url, envelope) }
    link.onReachabilityChange = { [weak self] in self?.reachabilityChanged() }
    if let context = link.receivedContext { receiveContext(context) }
    if !link.isReachable { connection = .phoneUnreachable }
  }

  public nonisolated static func uptimeMs() -> Int64 {
    Int64(ProcessInfo.processInfo.systemUptime * 1000)
  }

  public nonisolated static func pause(_ milliseconds: Int) async throws {
    try await Task.sleep(for: .milliseconds(milliseconds))
  }

  // MARK: The scene

  /// The watch's app is on the wrist and lit: a session is asked for and kept alive.
  public func becameActive() {
    active = true
    // The text sheet the face listened for is gone, whatever the person did there (contract 21
    // section 15).
    inputOpen = false
    if session == nil { connect() }
    startKeepAlive()
  }

  /// The wrist dropped or the app went away: the phone is told, and nothing plays.
  public func becameInactive() {
    active = false
    inputOpen = false
    keepAlive?.cancel()
    keepAlive = nil
    stopPlayback()
    guard let session else { return }
    self.session = nil
    endInbound()
    if link.isReachable { fire(.bye, session: session) }
  }

  private func reachabilityChanged() {
    if link.isReachable {
      if active, session == nil { connect() }
    } else {
      connection = .phoneUnreachable
      session = nil
      endInbound()
      stopPlayback()
    }
  }

  private func endInbound() {
    inbound.end()
    pendingInbound = []
  }

  // MARK: The session

  /// Asks the phone for a session. One ask at a time.
  public func connect() {
    guard connecting == nil else { return }
    guard link.isReachable else {
      connection = .phoneUnreachable
      return
    }
    connecting = Task {
      while await self.hello() {}
      self.connecting = nil
    }
  }

  /// Whether the phone went away and came back meanwhile, so it is to be asked again.
  private func hello() async -> Bool {
    let session = UUID().uuidString
    inbound.begin(session)
    pendingInbound = []
    outbound = WatchSequencer()
    let hello = WatchHello(
      watchId: watchId, version: ClientPolicy.watchVersion,
      minVersion: ClientPolicy.watchMinVersion,
      codecs: WatchCodec.supported)
    let answer = await exchange(.hello(hello), session: session)?.message
    guard active, link.isReachable, inbound.session == session else {
      endInbound()
      if answer == nil {
        connection = .phoneUnreachable
      } else if link.isReachable {
        fire(.bye, session: session)
      }
      return active && link.isReachable
    }
    guard let reply = answer else {
      connection = .phoneUnreachable
      endInbound()
      return false
    }
    switch reply {
    case .welcome(let welcome):
      let queued = pendingInbound
      pendingInbound = []
      // A new session starts sentence numbering from 1 on both sides.
      resetPlayback()
      self.session = session
      version = welcome.version
      engine = welcome.engine
      connection = .ready
      workspaces = welcome.workspaces
      if let current = selected {
        if !welcome.workspaces.contains(where: { $0.workspaceId == current }) {
          select(locally: welcome.selected ?? welcome.workspaces.first?.workspaceId)
        }
      } else if let chosen = welcome.selected {
        select(locally: chosen)
      } else {
        pickWhenNoneSelected()
      }
      ensureFace()
      if let selected {
        if selected != welcome.selected {
          selectUnconfirmed = true
          Task { await confirmPick() }
        } else {
          selectUnconfirmed = false
        }
      }
      welcome.state.map(apply(state:))
      if let reply = welcome.reply, reply.workspaceId == selected { replyText = reply.text }
      startKeepAlive()
      for (envelope, message) in queued { applyInbound(envelope, message) }
    case .ack(let ack) where ack.code == WatchAck.Code.unsupportedVersion:
      let newest = ack.versions?.max() ?? 0
      connection = .versionMismatch(phoneIsOlder: newest < ClientPolicy.watchMinVersion)
      endInbound()
    default:
      connection = .phoneUnreachable
      endInbound()
    }
    return false
  }

  /// Sends a message that has no answer to wait for. A message that does not go marks the phone
  /// away.
  private func fire(_ message: WatchMessage, session: String) {
    let sequence = message.orderKey != nil ? outbound.next() : nil
    let sent: WatchEnvelope
    do {
      sent = try message.envelope(version: version, session: session, sequence: sequence)
    } catch {
      return  // a message of ours past a limit: nothing to send
    }
    Task { [link] in
      do { _ = try await link.send(sent) } catch { self.connection = .phoneUnreachable }
    }
  }

  /// Sends a message and reads the phone's answer; nil when the phone did not answer.
  private func exchange(_ message: WatchMessage, session: String) async -> (
    envelope: WatchEnvelope, message: WatchMessage
  )? {
    do {
      // The version is not agreed until the phone answers a `hello`.
      let isHello: Bool
      if case .hello = message { isHello = true } else { isHello = false }
      let sent = try message.envelope(
        version: isHello ? ClientPolicy.watchVersion : version, session: session,
        sequence: message.orderKey != nil ? outbound.next() : nil)
      guard let answer = try await link.send(sent) else {
        return (WatchEnvelope(kind: WatchKind.ack.rawValue, session: session), .ack(.accepted))
      }
      return (answer, try WatchMessage(envelope: answer))
    } catch {
      return nil
    }
  }

  private func targetsOtherWorkspace(_ message: WatchMessage) -> Bool {
    switch message {
    case .select(let value), .stop(let value): value.workspaceId != selected
    case .prompt(let value): value.workspaceId != selected
    case .permissionAnswer(let value): value.workspaceId != selected
    default: false
    }
  }

  /// A command in the current session. When the phone has lost the session it is asked for again
  /// and the command is sent once more, only if it still targets the shown workspace.
  private func command(_ message: WatchMessage) async -> (
    envelope: WatchEnvelope, message: WatchMessage
  )? {
    guard let session = await ensureSession(), !targetsOtherWorkspace(message) else { return nil }
    let reply = await exchange(message, session: session)
    guard case .ack(let ack)? = reply?.message, ack.code == WatchAck.Code.helloNeeded else {
      // The phone answered in a live session: it is there, whatever failed before.
      if reply != nil, connection == .phoneUnreachable { connection = .ready }
      return reply
    }
    if self.session == session { self.session = nil }
    guard let renewed = await ensureSession(), !targetsOtherWorkspace(message) else { return nil }
    return await exchange(message, session: renewed)
  }

  private func ensureSession() async -> String? {
    if session == nil {
      connect()
      await connecting?.value
    }
    return session
  }

  private func startKeepAlive() {
    guard active, keepAlive == nil else { return }
    keepAlive = Task { [sleep] in
      while !Task.isCancelled {
        do { try await sleep(ClientPolicy.watchKeepAliveMs) } catch { return }
        await self.beat()
      }
    }
  }

  private func beat() async {
    guard active else { return }
    guard session != nil else {
      connect()
      return
    }
    // A ping that no one answers marks the phone away; the next one (or the person's next action)
    // tries again, with no loop of retries.
    if await command(.ping) == nil { connection = .phoneUnreachable }
    await confirmPick()
    ensureFace()
  }

  // MARK: What the phone says

  private func receiveContext(_ context: WatchEnvelope) {
    guard context.session == WatchEnvelope.contextSession, session == nil,
      case .workspaces(let list)? = Self.message(context)
    else { return }
    engine = list.engine
    apply(workspaces: list.workspaces)
    if selected == nil { select(locally: remembered(in: list.workspaces)) }
  }

  private func receive(_ envelope: WatchEnvelope) -> WatchEnvelope? {
    let message: WatchMessage
    do {
      message = try WatchMessage(envelope: envelope)
    } catch WatchRelayError.unsupportedVersion {
      let refusal = WatchAck(
        ok: false, code: WatchAck.Code.unsupportedVersion, versions: Array(WatchVersion.ours))
      return reply(.ack(refusal), to: envelope)
    } catch WatchRelayError.unknownKind {
      return reply(.ack(.refused(WatchAck.Code.unknownKind)), to: envelope)
    } catch {
      return reply(.ack(.refused(WatchAck.Code.malformed)), to: envelope)
    }
    if session == nil, envelope.session == inbound.session {
      pendingInbound.append((envelope, message))
      return reply(.ack(.accepted), to: envelope)
    }
    applyInbound(envelope, message)
    return reply(.ack(.accepted), to: envelope)
  }

  private func applyInbound(_ envelope: WatchEnvelope, _ message: WatchMessage) {
    guard inbound.admit(envelope, message) else { return }
    switch message {
    case .workspaces(let list):
      engine = list.engine
      apply(workspaces: list.workspaces)
      pickWhenNoneSelected()
    case .state(let state): apply(state: state)
    case .reply(let value) where value.workspaceId == selected:
      replyText = value.text
    case .sentence(let sentence): hear(sentence)
    case .speechChunk(let chunk): add(chunk)
    case .speechStop(let stop): silence(upTo: stop.upTo)
    default: break
    }
  }

  private func reply(_ message: WatchMessage, to envelope: WatchEnvelope) -> WatchEnvelope? {
    do {
      return try message.envelope(version: version, session: envelope.session)
    } catch {
      return nil  // the system answers a message that has no reply with an empty one
    }
  }

  /// The message an envelope holds, or nil when it is not one this watch reads.
  private static func message(_ envelope: WatchEnvelope) -> WatchMessage? {
    do { return try WatchMessage(envelope: envelope) } catch { return nil }
  }

  private func apply(workspaces list: [WatchWorkspace]) {
    workspaces = list
    if let selected, !list.contains(where: { $0.workspaceId == selected }) {
      let fallback = list.first?.workspaceId
      select(locally: fallback)
      if session != nil, fallback != nil {
        selectUnconfirmed = true
        Task { await confirmPick() }
      }
    }
    ensureFace()
  }

  /// The workspace the person showed last when the list still has it, else the list's first.
  private func remembered(in list: [WatchWorkspace]) -> String? {
    [memory.workspaceId].compactMap { $0 }.first { id in list.contains { $0.workspaceId == id } }
      ?? list.first?.workspaceId
  }

  /// A list arrived and nothing is shown (the phone had none to name when the session began, as
  /// when the engine had just been lost): the one shown last is shown again, or else the first,
  /// and the phone is told, so that what the person says goes to it.
  private func pickWhenNoneSelected() {
    guard selected == nil, let workspaceId = remembered(in: workspaces) else { return }
    select(locally: workspaceId)
    selectUnconfirmed = true
    Task { await confirmPick() }
  }

  /// Tells the phone which workspace is shown, one message at a time.
  /// When the phone does not answer it is told again on the next beat.
  private func confirmPick() async {
    guard !confirmingPick else { return }
    confirmingPick = true
    defer { confirmingPick = false }
    while selectUnconfirmed, let workspaceId = selected {
      let answer = await command(.select(WatchSelect(workspaceId: workspaceId)))
      // Another was chosen meanwhile: the phone is told that one now.
      if selected != workspaceId { continue }
      guard let answer, case .state(let state) = answer.message else { return }
      selectUnconfirmed = false
      if inbound.admit(answer.envelope, answer.message) { apply(state: state) }
    }
  }

  private func apply(state: WatchState) {
    guard state.workspaceId == selected else { return }
    working = state.working
    notice = state.notice
    ask = state.ask
  }

  /// The workspace shown changes on the watch's side only: the phone is told by `choose`.
  private func select(locally workspaceId: String?) {
    guard selected != workspaceId else { return }
    selected = workspaceId
    // The last choice survives an empty list: only a workspace is remembered.
    if let workspaceId { memory.workspaceId = workspaceId }
    // What was typed for another workspace does not follow the one shown now. An empty list
    // shows none, and keeps it: the phone in a pocket is when a person most needs it kept.
    if let unsentWorkspace, let workspaceId, unsentWorkspace != workspaceId { clearUnsent() }
    working = false
    ask = nil
    notice = nil
    replyText = ""
    stopPlayback()
    faceFolder = nil
    faceAvatarId = nil
    faceNotice = nil
    ensureFace()
  }

  // MARK: What the person does

  /// The person picks a workspace.
  /// When the phone does not hear it, it is told again on the next beat, as for a pick of the
  /// watch's own.
  public func choose(_ workspaceId: String) async {
    select(locally: workspaceId)
    selectUnconfirmed = true
    await confirmPick()
  }

  private func promptFits(_ words: String, workspaceId: String, key: String) -> Bool {
    guard WatchText.length(words) <= ClientPolicy.watchPromptChars else { return false }
    do {
      _ = try WatchMessage.prompt(WatchPrompt(workspaceId: workspaceId, key: key, text: words))
        .envelope(version: version, session: session ?? UUID().uuidString)
      return true
    } catch {
      return false
    }
  }

  /// The person's words become the workspace's next prompt. What does not get there is kept in
  /// `unsent`, to be sent again.
  public func send(_ text: String) async {
    let words = text.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !words.isEmpty else { return }
    let key = unsent == words ? (unsentKey ?? UUID().uuidString) : UUID().uuidString
    guard promptFits(words, workspaceId: selected ?? "w", key: key) else {
      notice = WatchWording.promptTooLong
      return
    }
    if notice == WatchWording.promptTooLong { notice = nil }
    stopPlayback()
    if unsent != words {
      unsentKey = key
      unsentWorkspace = nil
    }
    unsent = words
    // With no workspace shown there is nothing to send it to: it is kept, and goes when the
    // person sends it again once the list is there.
    guard let workspaceId = selected else { return }
    unsentWorkspace = workspaceId
    unsentKey = key
    let prompt = WatchPrompt(workspaceId: workspaceId, key: key, text: words)
    guard case .ack(let ack)? = await command(.prompt(prompt))?.message else {
      // Only mark unreachable if the workspace is still shown; a workspace change drops the send.
      if selected == workspaceId { connection = .phoneUnreachable }
      return
    }
    if ack.ok {
      // The answer is to this prompt: a second one, typed while it was in flight, has its own key
      // and stays.
      if unsentKey == key { clearUnsent() }
      notice = nil
    } else if ack.code == WatchAck.Code.engineOffline {
      engine = .offline
    } else if unsentKey == key {
      // Refused for this prompt: it is sent with a new key next time. A later prompt's key stays.
      unsentKey = nil
    }
  }

  private func clearUnsent() {
    unsent = nil
    unsentKey = nil
    unsentWorkspace = nil
  }

  /// Sends again what did not get through.
  public func resend() async {
    if let unsent { await send(unsent) }
  }

  /// The person stops the avatar: nothing plays and the phone stops the turn.
  public func stop() async {
    queue.stop(upTo: queue.highest)
    _ = assembler.stop(upTo: queue.highest)
    stopPlayback()
    guard let workspaceId = selected else { return }
    _ = await command(.stop(WatchSelect(workspaceId: workspaceId)))
  }

  /// The person answers the agent's question.
  public func answer(_ optionId: String) async {
    guard let workspaceId = selected, let ask else { return }
    let answer = WatchPermissionAnswer(
      workspaceId: workspaceId, requestId: ask.requestId, optionId: optionId)
    guard case .ack(let result)? = await command(.permissionAnswer(answer))?.message else {
      if selected == workspaceId { connection = .phoneUnreachable }
      return
    }
    // Answered, or no longer open: either way the question is closed on the watch.
    if result.ok || result.code == WatchAck.Code.unknownRequest {
      if self.ask?.requestId == ask.requestId { self.ask = nil }
    } else if result.code == WatchAck.Code.engineOffline {
      engine = .offline
    }
  }

  // MARK: Speech

  private func hear(_ sentence: WatchSentence) {
    // A sentence of a workspace that is not shown, or while the person is replying, is not said;
    // it is resolved at once, so the phone may go on.
    let said = !inputOpen && sentence.workspaceId == selected && sentence.speech != nil
    queue.announce(n: sentence.n, text: sentence.text, hasAudio: said)
    sentenceTimings[sentence.n] = WatchTiming.known(sentence.speech?.timings)
    settle(assembler.announce(n: sentence.n, speech: said ? sentence.speech : nil, atMs: now()))
    advance()
    scheduleTick()
  }

  private func add(_ chunk: WatchSpeechChunk) {
    settle(assembler.add(chunk, atMs: now()))
    advance()
  }

  private func silence(upTo n: Int) {
    if queue.stop(upTo: n) { player.stop() }
    _ = assembler.stop(upTo: n)
    advance()
  }

  private func settle(_ events: [WatchSpeechAssembler.Event]) {
    for event in events {
      switch event {
      case .complete(let n, let audio): queue.complete(n: n, audio: audio)
      case .dropped(let n): queue.drop(n: n)
      }
    }
  }

  /// Plays what is next, and says each sentence is done when it is.
  private func advance() {
    while let action = queue.next() {
      switch action {
      case .resolve(let n): sendPlayed(n)
      case .play(let n, _, let audio):
        speakingFlag = true
        speakingText = queue.playingText
        timings = sentenceTimings.removeValue(forKey: n) ?? []
        let begun = playback
        Task {
          let outcome = await player.play(audio)
          // The numbers of an earlier session are not those of this one.
          guard playback == begun else { return }
          queue.finished(n)
          // A sentence that could not play is still resolved, or the phone would wait for it.
          if outcome != .stopped { sendPlayed(n) }
          advance()
        }
        return
      }
    }
    speakingFlag = queue.isSpeaking
    speakingText = queue.playingText
  }

  /// Gives up on audio that stopped coming (`watchSpeechChunkWaitMs`) while sentences wait.
  private func scheduleTick() {
    guard ticking == nil else { return }
    ticking = Task { [sleep] in
      while queue.isSpeaking, !Task.isCancelled {
        do { try await sleep(ClientPolicy.watchSpeechChunkWaitMs) } catch { break }
        settle(assembler.expire(atMs: now()))
        advance()
      }
      ticking = nil
    }
  }

  /// Opening reply silences playback and frees the phone's window in case the person cancels.
  private func stopForReply() {
    guard speaking else { return }
    let highest = queue.highest
    stopPlayback()
    if highest > 0 { sendPlayed(highest) }
  }

  /// A new session numbers its sentences from 1.
  private func resetPlayback() {
    playback += 1
    sentenceTimings = [:]
    timings = []
    queue = WatchPlaybackQueue()
    assembler = WatchSpeechAssembler()
    player.stop()
    speakingFlag = false
    speakingText = nil
  }

  private func stopPlayback() {
    sentenceTimings = [:]
    queue.stop(upTo: queue.highest)
    _ = assembler.stop(upTo: queue.highest)
    player.stop()
    speakingFlag = false
    speakingText = nil
  }

  private func sendPlayed(_ n: Int) {
    if let session { fire(.speechPlayed(WatchSpeechPlayed(n: n)), session: session) }
  }

  // MARK: The face

  /// The selected workspace's face is asked for when the watch does not hold it.
  private func ensureFace() {
    guard let selected, let entry = workspaces.first(where: { $0.workspaceId == selected }),
      let faceId = entry.faceId
    else {
      faceFolder = nil
      faceAvatarId = nil
      faceNotice = nil
      return
    }
    if let folder = faceIds[faceId] ?? installer.folder(of: faceId) {
      faceIds[faceId] = folder
      faceFolder = folder
      faceAvatarId = entry.avatarId
      faceNotice = nil
      return
    }
    if faceAvatarId != entry.avatarId {
      faceFolder = nil
      faceAvatarId = nil
    }
    let waited = now() - (requestedFaces[faceId] ?? -Int64(ClientPolicy.watchIdleMs))
    guard session != nil, faceNotice == nil, waited >= Int64(ClientPolicy.watchIdleMs) else {
      return
    }
    requestedFaces[faceId] = now()
    Task {
      let answer = await command(.faceRequest(WatchFaceRequest(faceId: faceId)))?.message
      if case .ack(let ack)? = answer, ack.ok { return }
      requestedFaces[faceId] = nil
    }
  }

  /// Asks the phone for the selected workspace's face again after a failure.
  public func retryFace() {
    guard let selected, let entry = workspaces.first(where: { $0.workspaceId == selected }),
      let faceId = entry.faceId
    else { return }
    faceNotice = nil
    retriedFaces.remove(faceId)
    requestedFaces[faceId] = nil
    ensureFace()
  }

  private func keptFaceIds() -> Set<String> {
    var kept = Set(workspaces.compactMap(\.faceId))
    if let shown = faceFolder?.lastPathComponent { kept.insert(shown) }
    return kept
  }

  private func receiveFile(_ url: URL, _ metadata: WatchEnvelope) {
    guard case .face(let face)? = Self.message(metadata) else {
      Self.remove(url)
      return
    }
    let previous = faceInstallTask
    let installer = installer
    faceInstallTask = Task {
      await previous?.value
      let kept = keptFaceIds()
      faceIds = faceIds.filter { kept.contains($0.key) }
      let result = await Task.detached {
        installer.prune(keeping: kept)
        return Result { try installer.install(bundleAt: url, faceId: face.faceId) }
      }.value
      self.faceInstalled(face, result)
      Self.remove(url)
    }
  }

  private static func remove(_ url: URL) {
    do { try FileManager.default.removeItem(at: url) } catch {
      // The copy is in the app's temporary folder, which the system empties.
    }
  }

  private func faceInstalled(_ face: WatchFace, _ result: Result<URL, any Error>) {
    switch result {
    case .success(let folder):
      faceIds[face.faceId] = folder
      faceNotice = nil
      ensureFace()
      let kept = keptFaceIds()
      faceIds = faceIds.filter { kept.contains($0.key) }
      installer.prune(keeping: kept)
    case .failure(let error):
      // A package that fails a check is thrown away, and asked for once more.
      if retriedFaces.insert(face.faceId).inserted {
        requestedFaces[face.faceId] = nil
        ensureFace()
      } else if workspaces.first(where: { $0.workspaceId == selected })?.faceId == face.faceId {
        faceNotice =
          (error as? WatchFaceInstaller.Failure)?.reason
          ?? WatchFaceInstaller.Failure.invalidPackage.reason
      }
    }
  }
}
