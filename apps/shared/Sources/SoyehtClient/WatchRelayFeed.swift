import Foundation
import SoyehtProtocol
import SoyehtVoice
import SoyehtWatchRelay

/// What the relay follows of one workspace for the watches that show it: the avatar's replies as
/// text that grows and as sentences to say. It does for a watch what the voice loop does for the
/// phone (contract 21 section 7): the reply feed cuts sentences, and the gate drops what the
/// pane held before the watch came and the rest of a turn that was stopped.
@MainActor final class WatchRelayFeed {
  let workspaceId: String
  private let session: AvatarPaneSession
  private let activePrompt: () -> String?
  private let transcript: () -> [TranscriptMessage]
  private var replies = ReplyFeed()
  private var gate = AvatarSpeechGate()
  private var coalescer = WatchReplyCoalescer()
  /// Whether the latest text was cut: what is held back is that text.
  private var clipped = false
  private let now: () -> Int
  private let sleep: @Sendable (Int) async throws -> Void
  private var flushing: Task<Void, Never>?
  /// The text of a reply to show, and a sentence to say, as they become known.
  var onText: ((WatchReply) -> Void)?
  var onSentence: ((WatchSpeechFlow.Pending) -> Void)?

  init(
    workspaceId: String, session: AvatarPaneSession,
    transcript: @escaping () -> [TranscriptMessage],
    activePrompt: @escaping () -> String?, now: @escaping () -> Int,
    sleep: @escaping @Sendable (Int) async throws -> Void
  ) {
    self.workspaceId = workspaceId
    self.session = session
    self.transcript = transcript
    self.activePrompt = activePrompt
    self.now = now
    self.sleep = sleep
    // What the pane holds now is history: it is neither shown as news nor said.
    gate.begin(over: transcript())
    session.onReply = { [weak self] in self?.receive($0) }
  }

  func close() {
    session.onReply = nil
    flushing?.cancel()
  }

  private func receive(_ update: AvatarReplyUpdate) {
    guard gate.admits(update, activePrompt: activePrompt()) else { return }
    let text = WatchText.tail(
      SpeechText.speakable(update.markdown, streaming: !update.final), ClientPolicy.watchReplyChars)
    clipped = text.clipped
    let item = WatchReplyCoalescer.Item(id: update.id, text: text.text, final: update.final)
    if let due = coalescer.offer(item, atMs: now()) { emit(due) }
    scheduleFlush()
    let heard = replies.update(id: update.id, markdown: update.markdown, final: update.final)
    guard heard.accepted else { return }
    for sentence in heard.sentences {
      onSentence?(
        WatchSpeechFlow.Pending(workspaceId: workspaceId, replyId: update.id, text: sentence))
    }
  }

  /// The text that was held back goes when its interval is over.
  private func scheduleFlush() {
    guard flushing == nil, let due = coalescer.dueAtMs else { return }
    let wait = max(0, due - now())
    flushing = Task { [weak self, sleep] in
      do { try await sleep(wait) } catch { return }
      self?.flushing = nil
      self?.flush()
    }
  }

  /// The text that was held back for the interval, when its time has come.
  func flush() {
    if let due = coalescer.due(atMs: now()) { emit(due) }
  }

  private func emit(_ item: WatchReplyCoalescer.Item) {
    onText?(
      WatchReply(
        workspaceId: workspaceId, replyId: item.id, text: item.text, clipped: clipped,
        final: item.final))
  }

  /// The person stopped the avatar: the rest of the turn is not said, and not shown as news.
  func stop() {
    gate.cancel(over: transcript(), activePrompt: activePrompt())
    replies.cancel()
    coalescer = WatchReplyCoalescer()
    flushing?.cancel()
    flushing = nil
  }
}
