import Foundation
import SoyehtProtocol

/// The numbers the turn machine runs on, in whole milliseconds. The defaults are `x-clientPolicy.voice`
/// of `contracts/protocol.json`, the same numbers the desktop client reads; a case of
/// `contracts/vectors/voice-turns.json` may override any of them.
public struct VoiceTurnConfig: Equatable, Sendable {
  /// The length of one voice-activity frame.
  public var frameMs = ClientPolicy.voiceFrameMs
  /// A frame is voiced from this speech probability up, or from `endThreshold` up while the frame
  /// before it was voiced.
  public var startThreshold = ClientPolicy.voiceStartThreshold
  public var endThreshold = ClientPolicy.voiceEndThreshold
  /// How long voiced frames must run, without a break, to count as speech. A shorter run is a blip:
  /// it neither starts a turn nor breaks a silence.
  public var speechStartMs = ClientPolicy.voiceSpeechStartMs
  /// Audio kept from before the start was noticed, so the first word is not clipped.
  public var preRollMs = ClientPolicy.voicePreRollMs
  /// How far back the microphone's audio is still kept; a recognizer never starts from before it.
  public var historyMs = ClientPolicy.voiceHistoryMs
  /// Silence after speech before the end-of-turn model is asked.
  public var silenceMs = ClientPolicy.voiceSilenceMs
  /// The turn ends after this much silence, whatever the model says or whether it answered.
  public var incompleteSilenceMs = ClientPolicy.voiceIncompleteSilenceMs
  /// The recognizer has this long, after the end of a turn, to give its final text; then the last
  /// partial one is used.
  public var finalizeTimeoutMs = ClientPolicy.voiceFinalizeTimeoutMs
  /// How long the person must talk over the avatar, or over the wait for its reply, before it is
  /// worth hearing what they say.
  public var bargeInMs = ClientPolicy.voiceBargeInMs
  /// A listen for an interruption that has said something and decided nothing in this time is
  /// dropped; one that has said nothing is asked for its words at this time (a recognizer that reads
  /// the whole talk at its end says nothing before).
  public var probeTimeoutMs = ClientPolicy.voiceProbeTimeoutMs
  /// The microphone is not heard while the avatar speaks; only an explicit interrupt stops it.
  public var halfDuplex = false
  /// In half duplex, the microphone stays deaf this long after the avatar's voice ends, for the
  /// tail of the speaker.
  public var halfDuplexTailMs = ClientPolicy.voiceHalfDuplexTailMs
  /// Short replies of a listener, which do not take the turn from the avatar, separated by `|`.
  public var continuers = ClientPolicy.voiceContinuers.split(separator: "|").map(String.init)

  public init() {}
}

public enum VoiceTurnState: String, Equatable, Sendable {
  case idle, listening, thinking, speaking
}

/// Where the machine is inside a state: what the avatar's face and the controller act on.
public enum VoiceTurnPhase: String, Equatable, Sendable, CaseIterable {
  case off
  /// Listening, nobody is talking.
  case waiting
  /// Listening, the person is talking or paused for less than `silenceMs`.
  case hearing
  /// Listening, the pause is long enough that the end-of-turn model was asked.
  case deciding
  /// Thinking, the turn ended and the recognizer is producing its final text.
  case finalizing
  /// Thinking, the person's words went to the agent and no reply is audible yet.
  case waitingReply
  /// Thinking, someone talks and the machine listens to what they say.
  case probingWait
  /// Speaking, the reply is audible.
  case playing
  /// Speaking, someone has talked over the reply and the machine listens to what they say.
  case probing

  public var state: VoiceTurnState {
    switch self {
    case .off: .idle
    case .waiting, .hearing, .deciding: .listening
    case .finalizing, .waitingReply, .probingWait: .thinking
    case .playing, .probing: .speaking
    }
  }
}

/// What reaches the machine. Time is not an input of its own: it advances with the frames, which
/// arrive every `frameMs` while the microphone is on.
public enum VoiceTurnInput: Equatable, Sendable {
  case start
  case stop
  /// One voice-activity frame, stamped with the time its audio ended.
  case frame(probability: Double)
  /// The end-of-turn model's answer to the check `id`.
  case endOfTurn(id: Int, complete: Bool)
  case transcript(String, final: Bool)
  /// A sentence of a reply began to play.
  case sentenceStarted(String)
  /// The replies were played to their end, or ended with nothing to say.
  case replyFinished
  /// The person asked to stop, with a key or a click.
  case interrupt
}

/// What the machine asks of the controller. Times are milliseconds on the microphone's clock.
public enum VoiceTurnAction: Equatable, Sendable {
  /// Start a recognizer with the audio from `fromMs` on.
  case startTurn(fromMs: Int)
  case checkEndOfTurn(id: Int)
  /// Stop feeding the recognizer and wait for its final text.
  case finalizeTurn
  /// Drop the recognizer and what it heard.
  case discardTurn
  /// Send the person's words to the agent. `interrupted` is set when they talked over a reply,
  /// so the controller can say which part of it they heard.
  case submit(text: String, interrupted: Bool)
  case cancelReply
  case stopPlayback
  /// Start a recognizer on what is being said over the reply, or over the wait for it.
  case probeInterruption(fromMs: Int)
  /// The person stopped talking: stop feeding the probe's recognizer and wait for its final text.
  case finishProbe
  case dropProbe
}

/// The turn-taking rules of the voice loop (ADR 0166 section 5): when the person starts and ends a
/// turn, when the agent's words go out, and when the person talking over the avatar takes the turn.
/// It is a pure state machine: no clock, no audio, no IO. The Windows and Linux app implements the
/// same rules and passes the same cases (`contracts/vectors/voice-turns.json`).
public struct VoiceTurnMachine: Sendable {
  public private(set) var phase: VoiceTurnPhase = .off
  public var state: VoiceTurnState { phase.state }
  /// The machine has asked the recognizer for its final text and is waiting on it.
  var awaitingFinal: Bool {
    phase == .finalizing || ((phase == .probing || phase == .probingWait) && probeFinishing)
  }
  /// The words carried from earlier recognizers in the current turn.
  var carriedText: String { carried }

  func joinedTranscript(_ text: String) -> String {
    carried.isEmpty ? text : Self.joined(carried, text)
  }

  private let config: VoiceTurnConfig
  private let continuers: [[String]]
  private var voiced = false
  private var wasInSpeech = false
  private var runStart = 0
  /// The time of the last frame of speech (a voiced run of `speechStartMs` or more).
  private var speechEnd = 0
  private var ignoreUntil = 0
  /// The ids of the end-of-turn checks only grow: an answer for an older check is never taken.
  private var checkID = 0
  /// The recognizer's text for the turn so far, and its final text when it ended before the turn did.
  private var partial = ""
  private var finalText: String?
  /// The words of the recognizers that ended earlier in the same turn.
  private var carried = ""
  /// When the recognizer of the turn ended: a recognizer that starts after it never starts from
  /// audio the first one already heard.
  private var endedAt = 0
  private var finalizeStart = 0
  private var interrupted = false
  private var needsQuiet = false
  private var probeStart = 0
  private var probeFinishing = false
  /// When the probe's recognizer was asked for its words.
  private var probeFinishStart = 0
  /// The probe's recognizer has said something (a listener's noise, an echo, a doubt).
  private var probeText = false
  /// The tokens of the last two sentences played: what an echo of the speaker would repeat.
  private var spoken: [[String]] = []

  public init(_ config: VoiceTurnConfig = VoiceTurnConfig()) {
    self.config = config
    continuers = config.continuers.map(VoiceText.tokens).filter { !$0.isEmpty }
  }

  public mutating func handle(_ input: VoiceTurnInput, at: Int) -> [VoiceTurnAction] {
    switch input {
    case .start:
      guard phase == .off else { return [] }
      reset()
      phase = .waiting
      return []
    case .stop: return stop()
    case .frame(let probability): return frame(probability, at: at)
    case .endOfTurn(let id, let complete): return endOfTurn(id: id, complete: complete, at: at)
    case .transcript(let text, let final): return transcript(text, final: final, at: at)
    case .sentenceStarted(let text): return sentenceStarted(text)
    case .replyFinished: return replyFinished(at: at)
    case .interrupt: return interrupt(at: at)
    }
  }

  // MARK: Frames

  private mutating func frame(_ probability: Double, at: Int) -> [VoiceTurnAction] {
    guard at >= ignoreUntil else {
      voiced = false
      needsQuiet = false
      return []
    }
    let was = voiced
    voiced =
      probability >= config.startThreshold || (was && probability >= config.endThreshold)
    if voiced, !was { runStart = at - config.frameMs }
    // The hold on a new probe lasts until a frame is not voiced, in any phase.
    if !voiced { needsQuiet = false }
    let run = voiced ? at - runStart : 0
    let inSpeech = voiced && run >= config.speechStartMs
    let resumed = inSpeech && !wasInSpeech
    wasInSpeech = inSpeech
    if inSpeech { speechEnd = at }
    let silence = inSpeech ? 0 : at - speechEnd
    switch phase {
    case .off: return []
    case .waiting:
      guard inSpeech else { return [] }
      phase = .hearing
      beginTurn()
      return [.startTurn(fromMs: restart(at))]
    case .hearing:
      if inSpeech { return resumed ? resume(at) : [] }
      guard silence >= config.silenceMs else { return [] }
      checkID += 1
      phase = .deciding
      return [.checkEndOfTurn(id: checkID)]
    case .deciding:
      if inSpeech {
        phase = .hearing
        return resume(at)
      }
      return silence >= config.incompleteSilenceMs ? endTurn(at: at) : []
    case .finalizing:
      guard at - finalizeStart >= config.finalizeTimeoutMs else { return [] }
      return [.discardTurn] + complete(partial).filter { $0 != .discardTurn }
    case .waitingReply:
      guard voiced, !needsQuiet, run >= config.bargeInMs else { return [] }
      return startProbe(.probingWait, at: at)
    case .playing:
      guard !config.halfDuplex else { return [] }
      guard voiced, !needsQuiet, run >= config.bargeInMs else { return [] }
      return startProbe(.probing, at: at)
    case .probing, .probingWait:
      if at - probeStart >= config.probeTimeoutMs { return probeAtLimit(at) }
      guard !inSpeech, silence >= config.silenceMs, !probeFinishing else { return [] }
      return finishProbe(at)
    }
  }

  /// Where a recognizer started now begins in the audio: before the voice began, by the pre-roll,
  /// never before what is still kept, and never inside the deaf tail of the speaker.
  private func restart(_ at: Int) -> Int {
    max(0, runStart - config.preRollMs, at - config.historyMs, ignoreUntil, endedAt)
  }

  private mutating func beginTurn() {
    // A probe that was told to finish and was dropped (a listener's noise) says nothing about the
    // recognizer of the turn that begins now.
    probeFinishing = false
    partial = ""
    finalText = nil
    carried = ""
    endedAt = 0
  }

  /// The person talks again after the recognizer of the turn ended: a recognizer starts for the new
  /// speech, and what the first one heard is kept.
  private mutating func resume(_ at: Int) -> [VoiceTurnAction] {
    guard let ended = finalText else { return [] }
    carried = Self.joined(carried, ended)
    finalText = nil
    partial = ""
    return [.startTurn(fromMs: restart(at))]
  }

  private static func joined(_ first: String, _ second: String) -> String {
    let words = [first, second].map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
    return words.filter { !$0.isEmpty }.joined(separator: " ")
  }

  private mutating func startProbe(_ to: VoiceTurnPhase, at: Int) -> [VoiceTurnAction] {
    phase = to
    probeStart = at
    probeFinishing = false
    probeText = false
    beginTurn()
    return [.probeInterruption(fromMs: restart(at))]
  }

  /// The probe's recognizer is asked for its words.
  private mutating func finishProbe(_ at: Int) -> [VoiceTurnAction] {
    probeFinishing = true
    probeFinishStart = at
    return [.finishProbe]
  }

  /// The probe has lasted as long as it may. A recognizer that has said nothing is asked for its
  /// words now, not given up on: one that reads the whole turn at its end (a buffered recognizer)
  /// gives no text before then, so a talk-over longer than the limit would be lost with the words
  /// unread. The answer is waited for as long as a turn's final text is; a probe that has been
  /// heard to say something (an echo, a listener's noise) or does not answer is dropped.
  private mutating func probeAtLimit(_ at: Int) -> [VoiceTurnAction] {
    if probeFinishing {
      if at - probeFinishStart < config.finalizeTimeoutMs { return [] }
    } else if !probeText {
      return finishProbe(at)
    }
    return dropProbe(stillVoiced: voiced)
  }

  private mutating func dropProbe(stillVoiced: Bool) -> [VoiceTurnAction] {
    phase = phase == .probing ? .playing : .waitingReply
    needsQuiet = stillVoiced
    return [.dropProbe]
  }

  /// The turn is over: with the recognizer's text if it already ended, else by asking for it.
  private mutating func endTurn(at: Int) -> [VoiceTurnAction] {
    if let finalText { return complete(finalText) }
    phase = .finalizing
    finalizeStart = at
    return [.finalizeTurn]
  }

  /// The words of the turn are known: they go to the agent, or the turn was empty.
  private mutating func complete(_ text: String) -> [VoiceTurnAction] {
    let words = Self.joined(carried, text)
    let wasInterrupted = interrupted
    interrupted = false
    finalText = nil
    carried = ""
    guard !words.isEmpty else {
      phase = .waiting
      return [.discardTurn]
    }
    phase = .waitingReply
    return [.submit(text: words, interrupted: wasInterrupted)]
  }

  // MARK: Other inputs

  private mutating func endOfTurn(id: Int, complete: Bool, at: Int) -> [VoiceTurnAction] {
    guard phase == .deciding, id == checkID, complete else { return [] }
    return endTurn(at: at)
  }

  private mutating func transcript(_ text: String, final: Bool, at: Int) -> [VoiceTurnAction] {
    switch phase {
    case .hearing, .deciding:
      partial = text
      guard final else { return [] }
      return ended(with: text, at: at)
    case .finalizing:
      partial = text
      return final ? complete(text) : []
    case .probing, .probingWait:
      let tokens = VoiceText.tokens(text)
      probeText = probeText || !tokens.isEmpty
      let heard = tokens.isEmpty || isContinuer(tokens) ? Echo.yes : echo(of: tokens)
      switch heard {
      case .yes: return final ? dropProbe(stillVoiced: voiced) : []
      case .maybe where !final: return []
      default: break
      }
      let playing = phase == .probing
      phase = .hearing
      interrupted = playing
      partial = text
      let taken: [VoiceTurnAction] = playing ? [.stopPlayback, .cancelReply] : [.cancelReply]
      return final ? taken + ended(with: text, at: at) : taken
    default: return []
    }
  }

  /// The recognizer of the turn ended with `text`. When the person is still talking, a recognizer
  /// starts at once for the rest; otherwise one starts if they speak again before the turn ends.
  ///
  /// The recognizer heard the audio only until it was asked to finish (a probe that was told to
  /// finish at the pause or at the limit), and the audio spoken while it worked is for the next one:
  /// `endedAt` is that moment, not the time the final text came.
  private mutating func ended(with text: String, at: Int) -> [VoiceTurnAction] {
    finalText = text
    endedAt = probeFinishing ? probeFinishStart : at
    probeFinishing = false
    return phase == .hearing && wasInSpeech ? resume(at) : []
  }

  private mutating func sentenceStarted(_ text: String) -> [VoiceTurnAction] {
    switch phase {
    case .waiting, .waitingReply:
      phase = .playing
      spoken = [VoiceText.tokens(text)]
      if config.halfDuplex { voiced = false }
    case .playing, .probing:
      spoken = Array((spoken + [VoiceText.tokens(text)]).suffix(2))
    default: break
    }
    return []
  }

  private mutating func replyFinished(at: Int) -> [VoiceTurnAction] {
    let actions: [VoiceTurnAction]
    switch phase {
    case .waitingReply: actions = []
    case .playing, .probing:
      actions = phase == .probing ? [.dropProbe] : []
      if config.halfDuplex {
        voiced = false
        ignoreUntil = at + config.halfDuplexTailMs
      }
    case .probingWait: actions = [.dropProbe]
    default: return []
    }
    phase = .waiting
    return actions
  }

  private mutating func interrupt(at: Int) -> [VoiceTurnAction] {
    guard phase != .off, phase != .waiting else { return [] }
    let actions = stopping() + (agentIsWorking ? [.cancelReply] : [])
    if config.halfDuplex, phase == .playing || phase == .probing {
      ignoreUntil = at + config.halfDuplexTailMs
    }
    phase = .waiting
    interrupted = false
    voiced = false
    return actions
  }

  /// Turning the voice off stops playback and listening and leaves the agent to its work.
  private mutating func stop() -> [VoiceTurnAction] {
    let actions = stopping()
    reset()
    phase = .off
    return actions
  }

  private var agentIsWorking: Bool {
    [.waitingReply, .probingWait, .playing, .probing].contains(phase)
  }

  /// What drops what the loop itself has under way in the phase the machine is in.
  private func stopping() -> [VoiceTurnAction] {
    switch phase {
    case .off, .waiting, .waitingReply: []
    case .hearing, .deciding, .finalizing: [.discardTurn]
    case .probingWait: [.dropProbe]
    case .playing: [.stopPlayback]
    case .probing: [.dropProbe, .stopPlayback]
    }
  }

  private mutating func reset() {
    voiced = false
    wasInSpeech = false
    runStart = 0
    speechEnd = 0
    ignoreUntil = 0
    carried = ""
    endedAt = 0
    partial = ""
    finalText = nil
    interrupted = false
    needsQuiet = false
    probeFinishing = false
    spoken = []
  }

  // MARK: Interruption filter

  /// The whole text is made of listener noises, or the start of one.
  private func isContinuer(_ tokens: [String]) -> Bool {
    var index = 0
    while index < tokens.count {
      let rest = tokens[index...]
      if let match = continuers.first(where: { rest.starts(with: $0) }) {
        index += match.count
      } else {
        return continuers.contains { $0.starts(with: rest) }
      }
    }
    return true
  }

  private enum Echo { case yes, maybe, no }

  /// Whether the text repeats words of the last sentences played: the speaker heard by the
  /// microphone. Two words or more that appear together are an echo (the last may be unfinished). One
  /// word that appears in them decides nothing while it is a partial text, and is the person's only
  /// once it is final, after the pause: so "stop" always works, a little later when the avatar had
  /// said it too.
  private func echo(of tokens: [String]) -> Echo {
    let heard = spoken.flatMap { $0 }
    if tokens.count == 1 { return heard.contains { $0.hasPrefix(tokens[0]) } ? .maybe : .no }
    guard heard.count >= tokens.count else { return .no }
    let found = (0...(heard.count - tokens.count)).contains { start in
      tokens.indices.allSatisfy { offset in
        offset == tokens.count - 1
          ? heard[start + offset].hasPrefix(tokens[offset])
          : heard[start + offset] == tokens[offset]
      }
    }
    return found ? .yes : .no
  }
}
