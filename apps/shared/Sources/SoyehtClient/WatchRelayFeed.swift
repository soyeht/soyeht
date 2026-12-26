import Foundation
import SoyehtProtocol
import SoyehtVoice
import SoyehtWatchRelay

/// What the relay follows of one workspace for the watches that show it: the avatar's replies as
/// text that grows and as sentences to say. It does for a watch what the voice loop does for the
/// phone (contract 21 section 7): the reply feed cuts sentences, and the gate drops, from the
/// speech and never from the text, what the pane held before the watch came and the rest of a turn
/// that was stopped.
@MainActor final class WatchRelayFeed {
  let workspaceId: String
  /// The conversation this feed reads; the relay follows again when the pane has another.
  let session: AvatarPaneSession
  private let activePrompt: () -> String?
  private let transcript: () -> [TranscriptMessage]
  private var replies = ReplyFeed()
  private var gate = AvatarSpeechGate()
  private var coalescer = WatchReplyCoalescer()
  /// The latest reply as the watch is told it: what a watch that joins, or that is reachable
  /// again, is given (what the coalescer holds back is this text).
  private(set) var latest: WatchReply?
  private let now: () -> Int64
  private let sleep: @Sendable (Int) async throws -> Void
  private var flushing: Task<Void, Never>?
  /// The text of a reply to show, and a sentence to say, as they become known.
  var onText: ((WatchReply) -> Void)?
  var onSentence: ((WatchSpeechFlow.Pending) -> Void)?

  init(
    workspaceId: String, session: AvatarPaneSession,
    transcript: @escaping () -> [TranscriptMessage],
    activePrompt: @escaping () -> String?, now: @escaping () -> Int64,
    sleep: @escaping @Sendable (Int) async throws -> Void
  ) {
    self.workspaceId = workspaceId
    self.session = session
    self.transcript = transcript
    self.activePrompt = activePrompt
    self.now = now
    self.sleep = sleep
    // What the pane holds now is history for the speech: it is not said. Its last reply is the
    // text a watch that joins is shown.
    let held = transcript()
    gate.begin(over: held)
    latest = held.last(where: AvatarReplyDiff.isReply).map {
      Self.reply($0.localId, markdown: $0.text, final: $0.complete, in: workspaceId)
    }
    session.onHistoryLoaded = { [weak self] in self?.caughtUp($0) }
    session.onReply = { [weak self] in self?.receive($0) }
  }

  func close() {
    session.onHistoryLoaded = nil
    session.onReply = nil
    flushing?.cancel()
  }

  private func caughtUp(_ messages: [TranscriptMessage]) {
    gate.begin(over: messages)
    guard let last = messages.last(where: AvatarReplyDiff.isReply) else { return }
    let shown = Self.reply(last.localId, markdown: last.text, final: last.complete, in: workspaceId)
    guard latest != shown else { return }
    latest = shown
    onText?(shown)
  }

  private static func reply(
    _ id: String, markdown: String, final: Bool, in workspaceId: String
  ) -> WatchReply {
    let text = WatchText.tail(
      SpeechText.speakable(markdown, streaming: !final), ClientPolicy.watchReplyChars)
    return WatchReply(
      workspaceId: workspaceId, replyId: id, text: text.text, clipped: text.clipped, final: final)
  }

  private func receive(_ update: AvatarReplyUpdate) {
    // The text is shown whatever the speech does.
    let shown = Self.reply(
      update.id, markdown: update.markdown, final: update.final, in: workspaceId)
    latest = shown
    let item = WatchReplyCoalescer.Item(id: update.id, text: shown.text, final: update.final)
    if let due = coalescer.offer(item, atMs: now()) { emit(due) }
    scheduleFlush()
    guard gate.admits(update, activePrompt: activePrompt()) else { return }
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
    let wait = Int(clamping: max(0, due - now()))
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
    guard let latest, latest.replyId == item.id else { return }
    var sent = latest
    sent.text = item.text
    sent.final = item.final
    onText?(sent)
  }

  /// The person stopped the avatar: the rest of the turn is not said (its text still shows).
  func stop() {
    gate.cancel(over: transcript(), activePrompt: activePrompt())
    replies.cancel()
  }
}
