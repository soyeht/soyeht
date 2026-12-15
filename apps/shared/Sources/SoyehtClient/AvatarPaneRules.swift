import Foundation
import SoyehtProtocol
import SoyehtTheme

/// The pure rules of an avatar pane (ADR 0166 section 7): which pane is the avatar's, what the
/// avatar is doing, what the agent is told when the person talks over it, and which of the agent's
/// replies are said aloud. Nothing here reads the wire or the audio, so the tests are plain values.
public enum AvatarPaneRule {
  /// A workspace's avatar pane is its chief agent pane (contract 19 section 6); a workspace with
  /// no avatar binding has none.
  static func isChiefAgent(_ pane: Pane) -> Bool {
    pane.mode == .agent && pane.agent?.role == .chief
  }

  /// What the avatar's face shows. A person who talks is listened to; a reply that plays is
  /// spoken; a turn that runs is thought about, whether it came by voice or by keyboard. The
  /// turn machine of a loop that only speaks is "listening" while it waits, which is not a face
  /// that listens: nobody is heard.
  public static func state(
    voice: VoiceTurnState, phase: VoiceTurnPhase, hearsPerson: Bool, agentWorking: Bool
  ) -> AvatarState {
    switch voice {
    case .speaking: return .speaking
    case .thinking: return .thinking
    case .listening where hearsPerson && phase != .waiting: return .listening
    case .listening where hearsPerson && !agentWorking: return .listening
    case .listening, .idle: return agentWorking ? .thinking : .idle
    }
  }

  /// Which of the voice loop's modes the pane wants: the microphone open (a conversation by
  /// voice), the speaker alone (replies read aloud while the person types), or none. Voice
  /// outranks reading aloud, and a stage that is not shown is muted.
  public static func mode(voiceOn: Bool, speakReplies: Bool, stageShown: Bool) -> AvatarPaneMode {
    voiceOn ? .listening : (speakReplies && stageShown ? .speaking : .off)
  }

  /// The height of the avatar's stage in a pane whose body is `bodyHeight` tall, or its full
  /// height when the host does not know it. The picture gives way first: the transcript, the
  /// controls and the composer keep what the agent pane's floor measures for them, and the stage
  /// takes what is left, never more than its full height and never less than the collapsed one,
  /// a small face above the conversation.
  public static func stageHeight(bodyHeight: CGFloat?) -> CGFloat {
    let full = DesignTokens.Layout.avatarStageHeight
    guard let bodyHeight else { return full }
    let kept = CGFloat(
      PaneLayoutContentMetrics.agentControlsFixtureHeight
        + PaneLayoutContentMetrics.agentDividerHeight
        + PaneLayoutContentMetrics.agentTranscriptFixtureHeight
        + PaneLayoutContentMetrics.agentComposerFixtureHeight)
    return min(full, max(DesignTokens.Layout.avatarStageCollapsedHeight, bodyHeight - kept))
  }

  /// The words that go to the agent for a turn the person spoke. When the person talked over a
  /// reply, the agent is told how much of it was heard, as the ADR asks: what was said after
  /// that was not.
  public static func prompt(for turn: VoiceTurn) -> String {
    guard let heard = turn.heardOfInterruptedReply else { return turn.text }
    let note =
      heard.isEmpty
      ? "(I spoke over your last reply before hearing any of it.)"
      : "(I spoke over your last reply. I heard only: \"\(heard)\")"
    return note + "\n" + turn.text
  }
}

public enum AvatarPaneMode: String, Sendable {
  case off, speaking, listening
}

/// One message of the avatar as it grows: the shape a pane gives a voice loop, and a relay that
/// carries the avatar's words somewhere else (the watch) takes. `id` names the message: updates of
/// one id are one reply, and `final` says it will not grow.
public struct AvatarReplyUpdate: Equatable, Sendable {
  public let id: String
  public let markdown: String
  public let final: Bool

  public init(id: String, markdown: String, final: Bool) {
    self.id = id
    self.markdown = markdown
    self.final = final
  }
}

/// The replies of the agent in a pane's transcript, as the updates that came since the last look.
/// A message is a reply when the agent wrote it to the person: not a thought, a tool call, another
/// agent's message or a subagent's. What the transcript held when the diff was made is history and
/// is not reported again, and neither is a reply first seen from before the newest message the diff
/// had seen: an earlier page merged in front ("Load earlier") is older than what is happening now.
public struct AvatarReplyDiff: Sendable {
  private struct Seen: Equatable {
    let bytes: Int
    let final: Bool
  }

  private var seen: [String: Seen] = [:]
  /// The highest `seq` of any message seen so far; nil until one has been (the engine's first
  /// `seq` is 0, so a number cannot stand for "nothing").
  private var newest: UInt64?

  public init(history: [TranscriptMessage] = []) {
    for message in history {
      newest = Self.higher(newest, Self.seq(of: message))
      if Self.isReply(message) {
        seen[message.localId] = Seen(bytes: message.text.utf8.count, final: message.complete)
      }
    }
  }

  static func isReply(_ message: TranscriptMessage) -> Bool {
    message.role == .assistant && message.kind == .message && message.subagentId == nil
  }

  private static func seq(of message: TranscriptMessage) -> UInt64? { UInt64(message.seq) }

  private static func higher(_ one: UInt64?, _ other: UInt64?) -> UInt64? {
    switch (one, other) {
    case (let one?, let other?): max(one, other)
    default: one ?? other
    }
  }

  /// Whether the reply `id` was seen before: a pane read again holds replies it had not.
  func knows(_ id: String) -> Bool { seen[id] != nil }

  /// The ids of the replies in `messages`.
  static func replyIds(in messages: [TranscriptMessage]) -> [String] {
    messages.filter(isReply).map(\.localId)
  }

  /// The replies that grew or finished since the last call, oldest first.
  public mutating func updates(from messages: [TranscriptMessage]) -> [AvatarReplyUpdate] {
    var changed: [AvatarReplyUpdate] = []
    let before = newest
    for message in messages {
      let seq = Self.seq(of: message)
      newest = Self.higher(newest, seq)
      guard Self.isReply(message) else { continue }
      let now = Seen(bytes: message.text.utf8.count, final: message.complete)
      let known = seen[message.localId]
      guard known != now else { continue }
      seen[message.localId] = now
      // First seen, but older than what was already there: history, not news.
      if known == nil, let seq, let before, seq <= before { continue }
      guard now.bytes > 0 else { continue }
      changed.append(
        AvatarReplyUpdate(id: message.localId, markdown: message.text, final: message.complete))
    }
    return changed
  }
}

/// Which updates of the replies are spoken. A reply that was in the transcript when the voice
/// began is history. A reply that was cancelled is never spoken, nor is anything else of the turn
/// that was cancelled: the loop knows no more than the ids it has seen, so the pane drops the
/// messages of that turn, new ids included, until the agent has left it (contract 20 section 3).
public struct AvatarSpeechGate: Sendable {
  private var skipped: Set<String> = []
  private var cancelledPrompt: String?

  public init() {}

  /// The voice begins: what the transcript holds is not said. A cancelled turn stays cancelled
  /// until the agent has left it, a voice that began in between included (`admits` forgets it).
  public mutating func begin(over messages: [TranscriptMessage]) {
    skipped.formUnion(AvatarReplyDiff.replyIds(in: messages))
  }

  /// The pane was read again (a connection began, a session started): the replies it holds that
  /// `diff` had not seen are history, whatever they say, and are not spoken. A reply the voice was
  /// speaking stays in, and so does a cancellation: the voice goes on with what it knew.
  mutating func skipUnknown(in messages: [TranscriptMessage], to diff: AvatarReplyDiff) {
    skipped.formUnion(AvatarReplyDiff.replyIds(in: messages).filter { !diff.knows($0) })
  }

  /// The reply was cancelled while the agent ran `activePrompt` (nil when it had finished).
  public mutating func cancel(over messages: [TranscriptMessage], activePrompt: String?) {
    skipped.formUnion(AvatarReplyDiff.replyIds(in: messages))
    cancelledPrompt = activePrompt
  }

  public mutating func admits(_ update: AvatarReplyUpdate, activePrompt: String?) -> Bool {
    if let cancelledPrompt {
      if activePrompt == cancelledPrompt {
        skipped.insert(update.id)
      } else {
        self.cancelledPrompt = nil
      }
    }
    return !skipped.contains(update.id)
  }
}
