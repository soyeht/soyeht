import Foundation
import SoyehtProtocol

/// What a row of a terminal pane's rendered view is (contract 28, section 2). A message and a tool
/// call are the rows the agent conversation already draws (`TranscriptMessage`), so a phone has one
/// chat renderer; a question and the end of a turn are the view's own.
enum RenderedRow: Identifiable, Sendable {
  /// `truncated` says the engine cut the text: the terminal has all of it.
  case message(TranscriptMessage, revision: UInt64, truncated: Bool)
  case question(RenderedQuestion)
  case turnEnd(id: String, note: String)

  /// How far a message's row was written; other rows do not change.
  var revision: UInt64? {
    guard case .message(_, let revision, _) = self else { return nil }
    return revision
  }

  var id: String {
    switch self {
    case .message(let message, _, _): message.localId
    case .question(let question): question.itemId
    case .turnEnd(let id, _): id
    }
  }

  /// The row an item draws; `nil` for one that draws nothing (a turn that ended as turns end, or a
  /// kind a later engine sends).
  init?(_ item: RenderedItem) {
    switch item.kind {
    case .user_message, .assistant_text:
      self = .message(
        Self.message(
          item, role: item.kind == .user_message ? .user : .assistant, kind: .message),
        revision: UInt64(item.seq) ?? 0, truncated: item.truncated == true)
    case .tool_call:
      guard item.tool != nil else { return nil }
      self = .message(
        Self.message(item, role: .assistant, kind: .tool),
        revision: UInt64(item.seq) ?? 0, truncated: false)
    case .permission_request:
      guard let question = RenderedQuestion(item) else { return nil }
      self = .question(question)
    case .turn_end:
      guard let note = item.stopReason.flatMap(Self.note) else { return nil }
      self = .turnEnd(id: item.localId, note: note)
    case .unknown:
      return nil
    }
  }

  private static func message(_ item: RenderedItem, role: TranscriptRole, kind: TranscriptKind)
    -> TranscriptMessage
  {
    TranscriptMessage(
      localId: item.localId, generation: 0, seq: item.seq, role: role, kind: kind,
      text: item.text ?? "", complete: true, tool: item.tool)
  }

  private static func note(_ reason: TurnStopReason) -> String? {
    switch reason {
    case .cancelled: "Stopped"
    case .max_tokens: "The reply reached its length limit"
    case .refusal: "The model declined to answer"
    case .error: "The reply ended with an error"
    default: nil
    }
  }
}

/// A harness's question about a tool (contract 28, section 7). Its `options` are what a person may
/// answer here, and there are none when the person has to read it in the terminal (the engine did
/// not show the whole line) or when it is over.
struct RenderedQuestion: Equatable, Sendable {
  let itemId: String
  /// The harness's name of the tool.
  let tool: String
  /// The one line of what the tool is asked to do.
  let line: String
  let options: [PermissionOption]
  let waiting: Bool
  let truncated: Bool

  init?(_ item: RenderedItem) {
    guard item.kind == .permission_request else { return nil }
    itemId = item.localId
    tool = item.tool?.kind ?? ""
    line = item.tool?.title ?? ""
    waiting = item.tool?.status == .pending
    truncated = item.truncated == true
    options = waiting && !truncated ? item.options ?? [] : []
  }

  static func == (lhs: Self, rhs: Self) -> Bool {
    lhs.itemId == rhs.itemId && lhs.tool == rhs.tool && lhs.line == rhs.line
      && lhs.waiting == rhs.waiting && lhs.truncated == rhs.truncated
      && lhs.options.map(\.optionId) == rhs.options.map(\.optionId)
  }
}

extension RenderedView {
  /// Works out the rows and the waiting question of the items held, once per page: a screen asks
  /// for them at every keystroke, and a view holds up to the window of items.
  mutating func drawRows() {
    rows = items.compactMap(RenderedRow.init)
    latestRevision = rows.compactMap(\.revision).max() ?? 0
    waitingQuestion = nil
    for case .question(let question) in rows.reversed() where question.waiting {
      waitingQuestion = question
      return
    }
  }

  /// What an empty conversation says.
  var emptyNotice: String {
    switch status {
    case .pending:
      "The program has not written this conversation yet. The terminal shows its screen."
    case .unreadable:
      "This conversation cannot be read. The terminal shows what is on the screen."
    case .live: "Nothing has been said yet."
    case .loading, .unbound, .unknown, .unavailable: "No conversation to show."
    }
  }
}
