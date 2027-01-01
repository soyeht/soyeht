import Foundation
import SoyehtProtocol
import os

public struct AgentPaneView: Sendable {
  public var messages: [TranscriptMessage] = []
  /// The revision each message was last written at. A transcript row is redrawn only when its
  /// message's revision moved, so an update costs the changed message, not the transcript. The
  /// counter lives outside the view, so a revision is never reused: not after a replaced page,
  /// and not when a disconnect drops the view and a new one is made for the same pane.
  public internal(set) var revisions: [String: UInt64] = [:]
  /// The newest revision given out to this view: it moves with every message written.
  private(set) var latestRevision: UInt64 = 0
  private static let revisionClock = OSAllocatedUnfairLock(initialState: UInt64(0))
  public var permission: PermissionRequest?
  public var elicitation: ElicitationRequest?
  public var queue: [PromptItem] = []
  public var queuePaused = false
  public internal(set) var nextTranscriptCursor: String?
  /// How many times the conversation was started over: a page asked for before one is not of
  /// this conversation.
  private(set) var conversation = 0
  public var hasOlderMessages: Bool { nextTranscriptCursor != nil }
  public var notice: String?
  public var authMethods: [AuthMethod] = []
  /// Why the last sign-in did not finish; cleared when the next one starts or succeeds.
  public var signInFailure: String?
  /// Whether a sign-in or sign-out request is in flight for this pane.
  public internal(set) var accountRequestUnderWay = false
  public var harnessSwitch: AgentHarnessSwitchView?
  /// How many switches of the pane were started while it was held here.
  public internal(set) var switchesStarted = 0
  /// Where the transcript was left; a reference, so scrolling does not redraw every pane.
  public let scroll = AgentTranscriptScroll()

  public init() {}

  /// How `merge` placed a message. A streamed reply is the newest message, so it is `.replacedLast`
  /// or `.appended` and costs the same at any transcript length; only an older message needs a search.
  public enum MergeCost: Equatable, Sendable {
    case replacedLast, appended, searched
  }

  public func revision(of localId: String) -> UInt64 { revisions[localId] ?? 0 }

  /// The engine dropped the transcript (`pane.session_reset`): nothing held belongs to the pane.
  mutating func clearConversation() {
    messages = []
    revisions = [:]
    nextTranscriptCursor = nil
    conversation += 1
  }

  private static func order(_ message: TranscriptMessage) -> (UInt64, String) {
    (UInt64(message.seq) ?? 0, message.localId)
  }

  /// `revisions` knows every message only while the transcript was built through `merge`; a
  /// transcript assigned whole falls back to a search that learns the missing ones.
  private var tracksEveryMessage: Bool { revisions.count == messages.count }

  private mutating func stamp(_ localId: String) {
    latestRevision = Self.revisionClock.withLock { clock in
      clock &+= 1
      return clock
    }
    revisions[localId] = latestRevision
  }

  @discardableResult mutating func merge(_ incoming: TranscriptMessage) -> MergeCost {
    let message = incoming.light
    if tracksEveryMessage, let last = messages.last {
      if last.localId == message.localId, Self.order(last) == Self.order(message) {
        messages[messages.count - 1] = message
        stamp(message.localId)
        return .replacedLast
      }
      if revisions[message.localId] == nil, Self.order(last) < Self.order(message) {
        messages.append(message)
        stamp(message.localId)
        trimToWindow()
        return .appended
      }
    }
    replaceOrAdd(message)
    messages.sort { Self.order($0) < Self.order($1) }
    trimToWindow()
    return .searched
  }

  private mutating func replaceOrAdd(_ message: TranscriptMessage) {
    if let index = messages.firstIndex(where: { $0.localId == message.localId }) {
      messages[index] = message
    } else {
      messages.append(message)
    }
    for known in messages where revisions[known.localId] == nil { stamp(known.localId) }
    stamp(message.localId)
  }

  /// A page of history: sorted once, not once per message. A page can be older than what the view
  /// holds (it was read before the last updates), so it never undoes a message that is further
  /// along; a live update, which carries the whole message, always replaces.
  mutating func merge(_ page: [TranscriptMessage]) {
    guard !page.isEmpty else { return }
    var index = Dictionary(
      messages.enumerated().map { ($1.localId, $0) }, uniquingKeysWith: { _, latest in latest })
    var changed: [String] = []
    for incoming in page {
      let message = incoming.light
      if let known = index[message.localId] {
        guard message.supersedes(messages[known]) else { continue }
        messages[known] = message
      } else {
        index[message.localId] = messages.count
        messages.append(message)
      }
      changed.append(message.localId)
    }
    messages.sort { Self.order($0) < Self.order($1) }
    for known in messages where revisions[known.localId] == nil { stamp(known.localId) }
    for localId in changed { stamp(localId) }
  }

  /// The prompts that wait. One whose turn has started is in the transcript, and not here too.
  mutating func setQueue(_ waiting: EngineClient.WaitingPrompts) {
    let started = waiting.items.isEmpty ? [] : Set(messages.compactMap(\.promptId))
    queue = waiting.items.filter { !started.contains($0.promptId) }
    queuePaused = waiting.paused
  }

  mutating func mergeTranscriptPage(_ page: PaneTranscriptResult, replacing: Bool) {
    if replacing {
      messages = []
      revisions = [:]
      nextTranscriptCursor = page.nextCursor
    } else {
      nextTranscriptCursor = AgentTranscriptWindow.older(
        nextTranscriptCursor, page.nextCursor,
        newestHeld: messages.last.flatMap { UInt64($0.seq) },
        oldestHeld: messages.first.flatMap { UInt64($0.seq) })
    }
    merge(page.items)
    trimToWindow()
  }
}

extension TranscriptMessage {
  /// Whether this message is at least as far along as `known`, the one held with the same id: a
  /// finished message beats an unfinished one, a tool call further on beats one behind, and a
  /// longer text (in bytes) beats a shorter. A command's output has no text, so the one with more
  /// bytes beats the one with fewer.
  func supersedes(_ known: TranscriptMessage) -> Bool {
    if complete != known.complete { return complete }
    if complete { return true }
    if let tool, let heldTool = known.tool {
      return tool.status.progress >= heldTool.status.progress
    }
    if let terminal, let heldTerminal = known.terminal {
      return terminal.bytes.utf8.count >= heldTerminal.bytes.utf8.count
    }
    return text.utf8.count >= known.text.utf8.count
  }
}

extension ToolStatus {
  /// Whether a tool call is over, whichever way: a failed or cancelled call is a finished one.
  var isFinished: Bool { self == .completed || self == .failed || self == .cancelled }

  /// How far a tool call has got: waiting, running, or finished.
  fileprivate var progress: Int {
    switch self {
    case .pending: 0
    case .in_progress, .unknown: 1
    case .completed, .failed, .cancelled: 2
    }
  }
}
