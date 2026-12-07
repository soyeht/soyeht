import Foundation
import Observation
import SoyehtProtocol

/// What an avatar pane asks of the client it lives in: the pane's conversation and the means to
/// continue it. `EngineClient` is the host; a test passes its own.
@MainActor protocol AvatarPaneHost: AnyObject {
  /// The transcript of the pane. Reading it is what the session watches.
  func transcript(of paneId: String) -> [TranscriptMessage]
  /// Reads the pane's conversation again, so that what it says now is known.
  func refresh(_ paneId: String) async
  /// The prompt the agent is working on, or nil when it is not.
  func activePrompt(of paneId: String) -> String?
  /// A number that changes with each connection: what the pane said while one was away is read
  /// again, and is history.
  func connectionRevision() -> UInt64
  /// Sends the person's words as the pane's next prompt; throws when the engine did not take them.
  func submit(_ text: String, to paneId: String) async throws
  func cancelTurn(in paneId: String)
  /// Asks for the pane's growing replies to be delivered while `viewer` shows it: a pane nobody
  /// shows brings its text with the reload that follows the turn.
  func follow(_ paneId: String, viewer: AgentPaneViewer, _ following: Bool)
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
  public let avatarId: String
  /// The face and its state; nil when the device has no package for this avatar.
  public let stage: AvatarStageModel?
  /// The person asked for a conversation by voice (and it has not ended).
  public private(set) var voiceOn = false
  /// Why the voice is not running, in words for the person, until the next attempt.
  public private(set) var notice: String?
  public private(set) var state = AvatarState.idle
  /// Whether the replies are read aloud while the person types.
  public var speakReplies: Bool {
    get {
      access(keyPath: \.speakReplies)
      return preferences.bool(forKey: speakKey)
    }
    set {
      withMutation(keyPath: \.speakReplies) { preferences.set(newValue, forKey: speakKey) }
      reconcile()
    }
  }
  /// A function of each reply of the agent as it grows. Set before the replies it wants.
  @ObservationIgnored public var onReply: (@MainActor (AvatarReplyUpdate) -> Void)? {
    didSet { watchReplies() }
  }

  @ObservationIgnored private let host: any AvatarPaneHost
  @ObservationIgnored private let makeLoop: @MainActor () -> VoiceLoopController
  @ObservationIgnored private let preferences: UserDefaults
  @ObservationIgnored private let speakKey: String
  @ObservationIgnored private let viewer = AgentPaneViewer()
  @ObservationIgnored private var loop: VoiceLoopController?
  @ObservationIgnored private var mode = AvatarPaneMode.off
  @ObservationIgnored private var stageShown = false
  @ObservationIgnored private var closed = false
  /// The connection the last look saw, none before the first look.
  @ObservationIgnored private var connection: UInt64?
  /// The loop has run since the mode began, so a loop that is off again has ended by itself.
  @ObservationIgnored private var ranOnce = false
  @ObservationIgnored private var diff = AvatarReplyDiff()
  /// What the pane held when it began to be followed is read and is history: until then no reply
  /// is reported.
  @ObservationIgnored private var caughtUp = false
  @ObservationIgnored private var gate = AvatarSpeechGate()
  @ObservationIgnored private var working = false
  @ObservationIgnored private var following = false
  @ObservationIgnored private var generation = 0
  @ObservationIgnored private var watching = false

  init(
    paneId: String, workspaceId: String, avatarId: String, host: any AvatarPaneHost,
    stage: AvatarStageModel?,
    preferences: UserDefaults = .standard,
    makeLoop: @escaping @MainActor () -> VoiceLoopController
  ) {
    self.paneId = paneId
    self.avatarId = avatarId
    self.host = host
    self.stage = stage
    self.preferences = preferences
    self.makeLoop = makeLoop
    speakKey = "soyeht.avatar.speak.\(workspaceId)"
    stage?.voice = { [weak self] in self?.heardVoice() }
    watch()
    reconcile()
  }

  // MARK: What the person does

  /// The microphone button: a conversation by voice starts, or ends.
  public func toggleVoice() {
    voiceOn.toggle()
    notice = nil
    reconcile()
  }

  /// The stage is shown or not: a stage that is not shown does not read the replies aloud.
  public func setStageShown(_ shown: Bool) {
    guard stageShown != shown else { return }
    stageShown = shown
    reconcile()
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
    host.follow(paneId, viewer: viewer, false)
  }

  // MARK: Which of the loop's modes is wanted

  private func reconcile() {
    // A session that was closed is final: a stage that disappears afterwards does not restart it.
    let wanted =
      closed
      ? AvatarPaneMode.off
      : AvatarPaneRule.mode(
        voiceOn: voiceOn, speakReplies: speakReplies, stageShown: stageShown)
    guard wanted != mode else { return }
    loop?.stop()
    mode = wanted
    ranOnce = false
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
      // The loop starts after what the pane said before now is read as history.
      await catchUp()
      guard mode == wanted else { return }
      do {
        if wanted == .speaking { try loop.startSpeaking() } else { try await loop.start() }
      } catch {
        guard mode == wanted else { return }
        notice = error.localizedDescription
        if wanted == .listening { voiceOn = false }
        mode = .off
        self.loop = nil
        watchReplies()
      }
    }
  }

  /// The pane is followed: its conversation is read, and what it holds is history, neither
  /// reported nor spoken.
  private func catchUp() async {
    await host.refresh(paneId)
    guard following else { return }
    let messages = host.transcript(of: paneId)
    if !caughtUp {
      diff = AvatarReplyDiff(history: messages)
      caughtUp = true
    }
    gate.begin(over: messages)
  }

  private func makeConnectedLoop() -> VoiceLoopController {
    let loop = makeLoop()
    loop.onTurn = { [weak self] turn in self?.send(turn) }
    loop.onCancelReply = { [weak self] in self?.replyCancelled() }
    return loop
  }

  private func send(_ turn: VoiceTurn) {
    let text = AvatarPaneRule.prompt(for: turn)
    Task {
      do {
        try await host.submit(text, to: paneId)
      } catch {
        notice = error.localizedDescription
        loop?.replyEnded()
      }
    }
  }

  private func replyCancelled() {
    gate.cancel(over: host.transcript(of: paneId), activePrompt: host.activePrompt(of: paneId))
    host.cancelTurn(in: paneId)
  }

  // MARK: What is watched

  /// The replies are followed while something wants them: the voice, or a relay.
  private func watchReplies() {
    let wanted = !closed && (mode != .off || onReply != nil)
    guard wanted != following else { return }
    following = wanted
    caughtUp = false
    host.follow(paneId, viewer: viewer, wanted)
    watch()
    // A voice that starts catches up itself, before it begins.
    if wanted, mode == .off { Task { await catchUp() } }
  }

  /// What one look at the pane and the loop found. Reading it is what the session depends on.
  private struct Look {
    var messages: [TranscriptMessage]?
    var activePrompt: String?
    var connection: UInt64 = 0
    var voice: (state: VoiceTurnState, phase: VoiceTurnPhase, listens: Bool)?
    var failure: String?
  }

  private func look() -> Look {
    Look(
      messages: following ? host.transcript(of: paneId) : nil,
      activePrompt: host.activePrompt(of: paneId), connection: host.connectionRevision(),
      voice: loop.map { ($0.state, $0.phase, $0.listens) }, failure: loop?.failure)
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
    if let known = connection, known != look.connection, following, caughtUp {
      // A connection began: the pane is read again, and what it said meanwhile is history too.
      caughtUp = false
      Task { await catchUp() }
    }
    connection = look.connection
    let hears = look.voice?.listens ?? false
    let new = AvatarPaneRule.state(
      voice: look.voice?.state ?? .idle, phase: look.voice?.phase ?? .off, hearsPerson: hears,
      agentWorking: look.activePrompt != nil)
    if new != state {
      state = new
      stage?.state = new
    }
    if mode != .off { notice = look.failure }
    if let phase = look.voice?.phase, mode != .off {
      if phase != .off {
        ranOnce = true
      } else if ranOnce {
        // The audio stopped under the loop (a device removed): the conversation is over.
        if mode == .listening { voiceOn = false }
        mode = .off
        watchReplies()
      }
    }
    if caughtUp, let messages = look.messages {
      for update in diff.updates(from: messages) { reply(update, activePrompt: look.activePrompt) }
    }
    let busy = look.activePrompt != nil
    if working, !busy { loop?.replyEnded() }
    working = busy
  }

  private func reply(_ update: AvatarReplyUpdate, activePrompt: String?) {
    onReply?(update)
    guard mode != .off, gate.admits(update, activePrompt: activePrompt) else { return }
    loop?.replyUpdated(update.markdown, final: update.final, id: update.id)
  }

  /// What the stage hears: the audio of the sentence that plays, and how loud it is.
  private func heardVoice() -> AvatarStageVoice? {
    guard let loop, loop.currentSpeech != nil else { return nil }
    return AvatarStageVoice(position: loop.playbackPosition, level: loop.outputLevel)
  }
}
