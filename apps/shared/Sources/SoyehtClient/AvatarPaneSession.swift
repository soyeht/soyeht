import Foundation
import Observation
import SoyehtProtocol

/// What changed about the way a pane is read: a connection that began (what the pane said while
/// it was away is read again; the replies first seen in that read are not spoken, but are told to
/// the relay), or its session loaded again (the engine replays the transcript with ids of its own:
/// all of it is history, neither spoken nor told).
struct AvatarReadEpoch: Equatable {
  var connection: UInt64 = 0
  var replays: UInt64 = 0
}

/// The voice and hearing settings of an avatar pane, observed so changes take effect while running.
struct AvatarVoiceSettings: Equatable, Sendable {
  var hearingProvider: String?
  var hearingLanguage: String?
  var voiceProvider: String?
  var voiceId: String?

  init(hearing: AvatarHearing? = nil, voice: AvatarVoice? = nil) {
    hearingProvider = hearing?.providerId
    hearingLanguage = hearing?.language
    voiceProvider = voice?.providerId
    voiceId = voice?.voiceId
  }
}

/// What an avatar pane asks of the client it lives in: the pane's conversation and the means to
/// continue it. `EngineClient` is the host; a test passes its own.
@MainActor protocol AvatarPaneHost: AnyObject {
  /// The transcript of the pane. Reading it is what the session watches.
  func transcript(of paneId: String) -> [TranscriptMessage]
  /// Reads the pane's conversation again, so that what it says now is known; false when it could
  /// not be read.
  func refresh(_ paneId: String) async -> Bool
  /// The prompt the agent is working on, or nil when it is not.
  func activePrompt(of paneId: String) -> String?
  /// What changes each time the pane is read again for a reason of its own.
  func readEpoch(of paneId: String) -> AvatarReadEpoch
  /// Sends the person's words as the pane's next prompt and returns its id as soon as the engine
  /// took them; throws when it did not. A session sends through its own `submit`.
  func submit(_ text: String, to paneId: String) async throws -> String?
  /// Takes one waiting prompt out of the queue; one that no longer waits changes nothing. False
  /// when the request failed, which the person is shown.
  func removeQueued(_ promptId: String, in paneId: String) async -> Bool
  /// Asks the engine to cancel, also when no turn runs: a session stops with `stopTurn`.
  func cancelTurn(in paneId: String)
  /// Asks for the pane's growing replies to be delivered while `viewer` shows it: a pane nobody
  /// shows brings its text with the reload that follows the turn.
  func follow(_ paneId: String, viewer: AgentPaneViewer, _ following: Bool)
  /// What the pane says in place of the face of `avatarId` while this device has no package for it
  /// (contract 19 section 10): how the face is being made, or why it was not.
  func faceCaption(of avatarId: String) -> String
  /// Whether bringing the face of `avatarId` to this device failed and can be tried again.
  func canRetryFace(of avatarId: String) -> Bool
  /// Tries again to bring the face of `avatarId` to this device.
  func retryFace(of avatarId: String)
  /// The avatar's current voice and hearing settings, or nil when not observed.
  func voiceSettings(for paneId: String) -> AvatarVoiceSettings?
}

extension AvatarPaneHost {
  func faceCaption(of avatarId: String) -> String { AvatarBuildText.noPicture }
  func canRetryFace(of avatarId: String) -> Bool { false }
  func retryFace(of avatarId: String) {}
  func voiceSettings(for paneId: String) -> AvatarVoiceSettings? { nil }
}

/// The conversation with a workspace's avatar: the pane, the face, the voice. It wires what exists
/// (the voice loop of contract 20, the stage of contract 19, the agent pane of contract 04) and
/// holds no rule of its own beyond which of them is on: the person talks to the avatar by voice
/// or by keyboard, the avatar answers in the transcript, and aloud when the person wants it.
///
/// - Voice on: the microphone is open, the person's turns go to the agent as prompts, and its
///   replies are spoken whether the person's words came by voice or by keyboard.
/// - Speak replies, voice off: nothing is heard, and the replies are read aloud while the stage
///   is shown (a hidden stage is a muted one).
/// - Neither: the avatar only shows what the agent is doing.
///
/// What the agent says reaches `onReply` whichever of these is on, for a relay that carries the
/// avatar's words elsewhere (the watch).
@MainActor @Observable public final class AvatarPaneSession {
  public let paneId: String
  /// The avatar this session was made for.
  let avatarId: String
  /// The face and its state; nil when the device has no package for this avatar.
  public private(set) var stage: AvatarStageModel?
  /// The person asked for a conversation by voice (and it has not ended).
  public private(set) var voiceOn = false
  /// Why the voice is not running, in words for the person, until the next attempt or until the
  /// person closes it. The voice that runs, or ran last, is said before the conversation that
  /// ended before it.
  public var notice: String? { voiceNotice ?? submitNotice ?? conversationNotice }
  /// What the loop that runs says, or why the replies are no longer read aloud.
  private var voiceNotice: String?
  /// Why the last spoken turn was not taken by the engine, until closed, voice restarts or another
  /// turn is taken.
  private var submitNotice: String?
  /// Why the last conversation did not start, or ended by itself. The loop that reads aloud after it
  /// has no failure of its own, and does not clear this: the microphone is still refused.
  private var conversationNotice: String?
  public private(set) var state = AvatarState.idle
  /// Whether the replies are read aloud while the person types.
  public var speakReplies: Bool {
    get {
      access(keyPath: \.speakReplies)
      return preferences.bool(forKey: speakKey)
    }
    set {
      voiceNotice = nil
      submitNotice = nil
      keepSpeakReplies(newValue)
      reconcile()
    }
  }
  /// A function of each reply of the agent as it grows. Set before the replies it wants.
  @ObservationIgnored public var onReply: (@MainActor (AvatarReplyUpdate) -> Void)? {
    didSet { watchReplies() }
  }
  /// Told the transcript once the pane's history is loaded or replayed, so the watch relay can
  /// show the latest reply's text without speaking it as new.
  @ObservationIgnored var onHistoryLoaded: (@MainActor ([TranscriptMessage]) -> Void)?

  @ObservationIgnored private let host: any AvatarPaneHost
  @ObservationIgnored private let makeLoop: @MainActor () -> VoiceLoopController
  @ObservationIgnored private let updateLoop: (@MainActor (VoiceLoopController) -> Void)?
  @ObservationIgnored private let preferences: UserDefaults
  @ObservationIgnored private let speakKey: String
  @ObservationIgnored private let viewer = AgentPaneViewer()
  @ObservationIgnored private var loop: VoiceLoopController?
  @ObservationIgnored private var mode = AvatarPaneMode.off
  @ObservationIgnored private var voiceSettings: AvatarVoiceSettings?
  /// The views that show the stage: when a pane moves, the new view arrives before the old leaves.
  @ObservationIgnored private var stageViewers: Set<UUID> = []
  @ObservationIgnored private var closed = false
  /// The read epoch the last look saw, none before the first look.
  @ObservationIgnored private var epoch: AvatarReadEpoch?
  /// The session was loaded again since the last read landed: the next one is a replay.
  @ObservationIgnored private var replayed = false
  /// The diff and the gate were made for this follow: a later read adds to them.
  @ObservationIgnored private var baselined = false
  /// A read of the pane that did not land, with what the pane held then: it is asked for again
  /// when the pane has news, a few times. A change of the voice alone is no news of the pane.
  private struct FailedRead: Equatable {
    let count: Int
    let last: String?
    let activePrompt: String?

    init(messages: [TranscriptMessage], activePrompt: String?) {
      count = messages.count
      last = messages.last?.text
      self.activePrompt = activePrompt
    }
  }
  @ObservationIgnored private var failedRead: FailedRead?
  /// What was already known when a read of the pane began, and prompts started since then before
  /// the read landed.
  private struct PendingPrompts {
    var known: Set<String>
    var started: Set<String> = []
  }

  /// The voice began, and the read that makes what the pane holds history for it has not landed:
  /// the next read that lands does it.
  var voiceStartPending: Bool { voiceStart }
  @ObservationIgnored private var voiceStart = false
  @ObservationIgnored private var pendingPrompts: PendingPrompts?
  @ObservationIgnored private var readTries = 0
  /// The failure of the running loop that the person closed: it is not said again.
  @ObservationIgnored private var closedFailure: String?
  /// The replies that came while the loop was still starting: it says them when it has started,
  /// and the loop that reads aloud says them when a conversation did not.
  @ObservationIgnored private var unheard: [AvatarReplyUpdate] = []
  /// The loop has run since the mode began, so a loop that is off again has ended by itself.
  @ObservationIgnored private var ranOnce = false
  @ObservationIgnored private var diff = AvatarReplyDiff()
  /// What the pane held when it began to be followed is read and is history: until then no reply
  /// is reported.
  @ObservationIgnored private var caughtUp = false
  @ObservationIgnored private var gate = AvatarSpeechGate()
  @ObservationIgnored private var working = false
  /// The prompt of the person's last words, until its turn is seen to run or they stop it, and how
  /// many the engine has not answered for.
  @ObservationIgnored private var sentPrompt: String?
  @ObservationIgnored private var leaving = 0
  /// Words the person stopped as they waited: if their turn begins all the same, it is cancelled.
  @ObservationIgnored private var stopping: String?
  @ObservationIgnored private var following = false
  @ObservationIgnored private var generation = 0
  @ObservationIgnored private var watching = false

  init(
    paneId: String, workspaceId: String, avatarId: String, host: any AvatarPaneHost,
    stage: AvatarStageModel?,
    preferences: UserDefaults = .standard,
    makeLoop: @escaping @MainActor () -> VoiceLoopController,
    updateLoop: (@MainActor (VoiceLoopController) -> Void)? = nil
  ) {
    self.paneId = paneId
    self.avatarId = avatarId
    self.host = host
    self.stage = stage
    self.preferences = preferences
    self.makeLoop = makeLoop
    self.updateLoop = updateLoop
    speakKey = "soyeht.avatar.speak.\(workspaceId)"
    stage?.voice = { [weak self] in self?.heardVoice() }
    watch()
    reconcile()
  }

  /// The package on the device changed: the pane draws the new face. The voice that moves the
  /// mouth follows the stage it is given.
  func replaceStage(_ new: AvatarStageModel?) {
    guard !closed else { return }
    new?.voice = { [weak self] in self?.heardVoice() }
    new?.state = state
    stage = new
  }

  // MARK: What the person does

  /// What the pane says in place of a face this device does not have: how it is being made, or why
  /// it was not.
  public var faceCaption: String { host.faceCaption(of: avatarId) }

  /// Whether bringing the face to this device failed and can be tried again.
  var canRetryFace: Bool { host.canRetryFace(of: avatarId) }

  /// Tries again to bring the face to this device.
  func retryFace() { host.retryFace(of: avatarId) }

  /// The microphone button: a conversation by voice starts, or ends.
  public func toggleVoice() {
    guard !closed else { return }
    voiceOn.toggle()
    (voiceNotice, submitNotice, conversationNotice) = (nil, nil, nil)
    reconcile()
  }

  /// The person closed the notice.
  func dismissNotice() {
    closedFailure = loop?.failure
    (voiceNotice, submitNotice, conversationNotice) = (nil, nil, nil)
  }

  /// The viewer of a client that shows the stage in one place.
  public static let onlyViewer = UUID()

  /// The stage is shown or not: a stage that is not shown does not read the replies aloud.
  public func setStageShown(_ shown: Bool, viewer: UUID = onlyViewer) {
    let changed = shown ? stageViewers.insert(viewer).inserted : stageViewers.remove(viewer) != nil
    if changed { reconcile() }
  }

  /// The person pressed the key or clicked to stop the avatar.
  public func interrupt() { loop?.interrupt() }

  /// The pane is gone: the voice stops and nothing is watched.
  func close() {
    closed = true
    generation += 1
    watching = false
    loop?.stop()
    loop = nil
    mode = .off
    forgetStart()
    host.follow(paneId, viewer: viewer, false)
  }

  // MARK: Which of the loop's modes is wanted

  /// `resuming`: a conversation never opened its microphone, and reading aloud goes on where the
  /// press of the button left it, with the replies that came meanwhile.
  private func reconcile(resuming: Bool = false) {
    // A session that was closed is final: a stage that disappears afterwards does not restart it.
    let wanted =
      closed
      ? AvatarPaneMode.off
      : AvatarPaneRule.mode(
        voiceOn: voiceOn, speakReplies: speakReplies, stageShown: !stageViewers.isEmpty)
    guard wanted != mode else { return }
    loop?.stop()
    mode = wanted
    ranOnce = false
    closedFailure = nil
    if !resuming { forgetStart() }
    watchReplies()
    // A loop is made when it starts, from the avatar as it is then (its voice, its language).
    guard wanted != .off else {
      loop = nil
      return
    }
    let loop = makeConnectedLoop()
    self.loop = loop
    watch()
    Task {
      // The voice may have ended before this ran, or ended and begun again (on, off, on): the
      // loop is the one this task made, not just a mode that is wanted again. A loop that was
      // replaced asks nothing and starts nothing.
      guard self.loop === loop else { return }
      // The loop starts after what the pane said before now is read as history.
      if !resuming { await catchUp(voiceStarts: true) }
      guard self.loop === loop else { return }
      do {
        if wanted == .speaking { try loop.startSpeaking() } else { try await loop.start() }
      } catch {
        guard self.loop === loop else { return }
        voiceEnded(because: error.localizedDescription)
        return
      }
      guard self.loop === loop else { return }
      ranOnce = true
      let waiting = unheard
      unheard = []
      for update in waiting { say(update, on: loop) }
      // A loop that has ended again already says it to this look.
      watch()
    }
  }

  /// The voice did not start, or ended by itself. A conversation costs the conversation only: while
  /// the person wants the replies read aloud, that goes on. So it does when the system stopped the
  /// reading aloud (a call, headphones unplugged): the reply being read is over, the next one is
  /// read, and there is nothing to tell. When the reading aloud could not start, or a sentence had
  /// no speaker, its button goes out: it is never lit over replies nobody hears.
  private func voiceEnded(because reason: String?) {
    let neverOpened = mode == .listening && !ranOnce
    let interrupted = mode == .speaking && ranOnce && loop?.phase == .off
    if let loop, loop.phase != .off { loop.stop() }
    loop = nil
    if mode == .listening {
      voiceOn = false
      (voiceNotice, submitNotice, conversationNotice) = (nil, nil, reason)
    } else if interrupted {
      voiceNotice = nil
    } else {
      voiceNotice = reason
      keepSpeakReplies(false)
    }
    mode = .off
    reconcile(resuming: neverOpened)
    guard mode == .off else { return }
    forgetStart()
    watchReplies()
  }

  private func keepSpeakReplies(_ on: Bool) {
    withMutation(keyPath: \.speakReplies) { preferences.set(on, forKey: speakKey) }
  }

  /// Nothing waits for the voice that was starting.
  private func forgetStart() {
    voiceStart = false
    pendingPrompts = nil
    unheard = []
  }

  /// Records what prompts are already known while a read of the pane has not landed.
  private func beginPendingPrompts() {
    guard pendingPrompts == nil else { return }
    var known = Set(host.transcript(of: paneId).compactMap(\.promptId))
    if let active = host.activePrompt(of: paneId) { known.insert(active) }
    pendingPrompts = PendingPrompts(known: known)
  }

  /// The voice begins: what the pane holds is history for it.
  private func beginVoice(over messages: [TranscriptMessage]) {
    gate.begin(over: messages)
    unheard = []
  }

  /// The pane is followed: its conversation is read, and what it holds is history, neither
  /// reported nor spoken. Read again (a connection began, a session was loaded again), what it
  /// holds that was not seen is history too, and what the voice was speaking, and a cancellation,
  /// go on. `voiceStarts`: the voice begins now, and what is said now is not for it.
  private func catchUp(voiceStarts: Bool = false) async {
    if voiceStarts {
      // What the pane holds when the voice begins is history for it, a reply that still grows
      // included. A pane that is current says it now; one that is not says it when its read lands
      // (so a pending start implies a pane that is not current).
      if caughtUp {
        beginVoice(over: host.transcript(of: paneId))
      } else {
        voiceStart = true
        beginPendingPrompts()
      }
    }
    let asked = host.readEpoch(of: paneId)
    let landed = await host.refresh(paneId)
    // A read asked for before the pane was read again (a session replayed) does not cover that
    // read: the look that saw the epoch change has begun another.
    guard following, host.readEpoch(of: paneId) == asked else { return }
    guard landed else {
      failedRead = FailedRead(
        messages: host.transcript(of: paneId), activePrompt: host.activePrompt(of: paneId))
      return
    }
    failedRead = nil
    readTries = 0
    let messages = host.transcript(of: paneId)
    if !caughtUp {
      let started = pendingPrompts?.started ?? []
      let history =
        started.isEmpty
        ? messages
        : messages.filter { $0.promptId.map { !started.contains($0) } ?? true }
      if baselined, !replayed {
        gate.skipUnknown(in: history, to: diff)
      } else {
        diff = AvatarReplyDiff(history: history)
        gate.begin(over: history)
        onHistoryLoaded?(history)
        if replayed {
          loop?.replyEnded(turnEnded: host.activePrompt(of: paneId) == nil, finishPending: true)
        }
        baselined = true
        replayed = false
      }
      if voiceStart {
        beginVoice(over: history)
        voiceStart = false
      }
      pendingPrompts = nil
      caughtUp = true
      // What the page holds past the baseline (a reply that goes on) is reported by a look now:
      // nothing may change after it to bring one.
      watch()
    }
  }

  /// The turn that runs, when it began after a voice whose read has not landed.
  private func noteTurn(_ active: String?) {
    guard let active, pendingPrompts?.known.contains(active) == false else { return }
    pendingPrompts?.started.insert(active)
  }

  private func makeConnectedLoop() -> VoiceLoopController {
    let loop = makeLoop()
    loop.onTurn = { [weak self] turn in self?.send(turn) }
    loop.onCancelReply = { [weak self] in self?.replyCancelled() }
    return loop
  }

  private func send(_ turn: VoiceTurn) {
    let sending = submit(AvatarPaneRule.prompt(for: turn))
    Task {
      do {
        try await sending.value
      } catch {
        submitNotice = error.localizedDescription
        loop?.replyEnded(turnEnded: true, finishPending: false)
      }
    }
  }

  private func replyCancelled() {
    gate.cancel(over: host.transcript(of: paneId), activePrompt: host.activePrompt(of: paneId))
    stopTurn()
  }

  /// Sends the person's words, said here or on the watch, as the pane's next prompt.
  func submit(_ text: String) -> Task<Void, any Error> {
    loop?.clearRecognizerTimeout()
    leaving += 1
    return Task {
      defer { leaving -= 1 }
      sentPrompt = try await host.submit(text, to: paneId)
      submitNotice = nil
      if let sentPrompt { pendingPrompts?.started.insert(sentPrompt) }
    }
  }

  /// Whether the turn of `prompt` began, as far as it matters to a stop: with no turn running, to
  /// take it out of the queue is right either way.
  private func began(_ prompt: String, active: String?) -> Bool {
    guard let active else { return false }
    return active == prompt || host.transcript(of: paneId).contains { $0.promptId == prompt }
  }

  /// The person stopped the avatar, here or on the watch. Words of theirs that still wait are
  /// taken out alone, so that no message in front of them is. Otherwise the turn that runs is
  /// cancelled, or the words whose prompt has no id yet. Often there is neither and only the voice
  /// plays: a cancel would then take the next waiting message, which nobody asked for.
  ///
  /// The turn may begin before the engine is asked to take the words out, which then takes
  /// nothing. The wish to stop stays with that prompt, and `take` cancels it when it is seen to run.
  func stopTurn() {
    let active = host.activePrompt(of: paneId)
    if leaving == 0, let words = sentPrompt, !began(words, active: active) {
      (sentPrompt, stopping) = (nil, words)
      Task {
        guard await !host.removeQueued(words, in: paneId), stopping == words else { return }
        // The person saw the failure and sees the words wait: their turn is not cancelled later.
        stopping = nil
        if sentPrompt == nil { sentPrompt = words }
      }
    } else if active != nil || leaving > 0 {
      if stopping == active { stopping = nil }
      host.cancelTurn(in: paneId)
    }
  }

  // MARK: What is watched

  /// The replies are followed while something wants them: the voice, or a relay.
  private func watchReplies() {
    let wanted = !closed && (mode != .off || onReply != nil)
    guard wanted != following else { return }
    following = wanted
    caughtUp = false
    baselined = false
    failedRead = nil
    readTries = 0
    host.follow(paneId, viewer: viewer, wanted)
    watch()
    // A voice that starts catches up itself, before it begins.
    if wanted, mode == .off { Task { await catchUp() } }
  }

  /// What one look at the pane and the loop found. Reading it is what the session depends on.
  private struct Look {
    var messages: [TranscriptMessage]?
    var activePrompt: String?
    var epoch = AvatarReadEpoch()
    var settings: AvatarVoiceSettings?
    var voice: (state: VoiceTurnState, phase: VoiceTurnPhase, listens: Bool)?
    var failure: String?
    var lacksSpeaker = false
  }

  private func look() -> Look {
    Look(
      messages: following ? host.transcript(of: paneId) : nil,
      activePrompt: host.activePrompt(of: paneId), epoch: host.readEpoch(of: paneId),
      settings: host.voiceSettings(for: paneId),
      voice: loop.map { ($0.state, $0.phase, $0.listens) }, failure: loop?.failure,
      lacksSpeaker: loop?.lacksSpeaker ?? false)
  }

  /// Looks, and looks again when anything looked at changes: one look is armed at a time.
  private func watch() {
    guard !closed else { return }
    generation += 1
    watching = true
    let mine = generation
    let found = withObservationTracking(
      { look() },
      onChange: { [weak self] in
        Task { @MainActor in
          guard let self, self.watching, self.generation == mine else { return }
          self.watch()
        }
      })
    take(found)
  }

  private func take(_ look: Look) {
    if let known = epoch, known != look.epoch, following {
      // The pane is read again: what it said meanwhile is history too.
      caughtUp = false
      failedRead = nil
      readTries = 0
      if known.replays != look.epoch.replays { replayed = true }
      if mode != .off { beginPendingPrompts() }
      Task { await catchUp() }
    } else if let failed = failedRead, following,
      readTries + 1 < ClientPolicy.capsFollowedReadTries,
      failed != FailedRead(messages: look.messages ?? [], activePrompt: look.activePrompt)
    {
      failedRead = nil
      readTries += 1
      Task { await catchUp() }
    }
    epoch = look.epoch
    if let current = look.settings {
      if let previous = voiceSettings, previous != current, mode != .off, let loop {
        updateLoop?(loop)
      }
      voiceSettings = current
    }
    noteTurn(look.activePrompt)
    if sentPrompt == look.activePrompt { sentPrompt = nil }
    if let stopping, stopping == look.activePrompt {
      self.stopping = nil
      gate.cancel(over: host.transcript(of: paneId), activePrompt: stopping)
      host.cancelTurn(in: paneId)
    }
    let hears = look.voice?.listens ?? false
    let new = AvatarPaneRule.state(
      voice: look.voice?.state ?? .idle, phase: look.voice?.phase ?? .off, hearsPerson: hears,
      agentWorking: look.activePrompt != nil)
    if new != state {
      state = new
      stage?.state = new
    }
    if mode != .off {
      if look.failure == nil { closedFailure = nil }
      voiceNotice = look.failure == closedFailure ? nil : look.failure
    }
    if let phase = look.voice?.phase, mode != .off {
      // The audio stopped under the loop (a device removed, a call), or there is no speaker to read
      // on. A conversation with no speaker goes on: the person is still heard.
      if ranOnce, phase == .off || (mode == .speaking && look.lacksSpeaker) {
        voiceEnded(because: look.failure)
      }
    }
    if caughtUp, let messages = look.messages {
      for update in diff.updates(from: messages) { reply(update, activePrompt: look.activePrompt) }
    }
    let busy = look.activePrompt != nil
    if !working, busy {
      submitNotice = nil
      if look.voice?.phase != .waitingReply { loop?.clearRecognizerTimeout() }
    }
    if working, !busy { loop?.replyEnded() }
    working = busy
  }

  private func reply(_ update: AvatarReplyUpdate, activePrompt: String?) {
    onReply?(update)
    guard mode != .off, gate.admits(update, activePrompt: activePrompt) else { return }
    guard let loop else { return }
    if loop.phase == .off || !unheard.isEmpty {
      unheard.removeAll { $0.id == update.id }
      unheard.append(update)
    } else {
      say(update, on: loop)
    }
  }

  private func say(_ update: AvatarReplyUpdate, on loop: VoiceLoopController) {
    loop.replyUpdated(update.markdown, final: update.final, id: update.id)
  }

  /// What the stage hears: the audio of the sentence that plays, and how loud it is.
  private func heardVoice() -> AvatarStageVoice? {
    guard let loop, loop.currentSpeech != nil else { return nil }
    return AvatarStageVoice(position: loop.playbackPosition, level: loop.outputLevel)
  }
}
