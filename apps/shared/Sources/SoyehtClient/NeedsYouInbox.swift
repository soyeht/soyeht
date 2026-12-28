import Foundation
import SoyehtProtocol

/// The state of a pane in the needs-you inbox (contract 24).
public enum NeedsYouState: String, Sendable, CaseIterable {
  case needsYou = "needs_you"
  case error
  case working
  case done

  /// The word of the state, which a row says to a screen reader and a line falls back to.
  public var label: String {
    switch self {
    case .needsYou: "Needs you"
    case .error: "Error"
    case .working: "Working"
    case .done: "Done"
    }
  }

  /// The palette role of the state's dot.
  public var dot: StateDot {
    switch self {
    case .needsYou: .accent
    case .error: .warning
    case .working: .success
    case .done: .muted
    }
  }
}

/// What the person has not seen of the last turn of a pane.
public enum UnseenTurnOutcome: String, Equatable, Sendable {
  case reply
  case failure
}

public enum NeedsYouFilter: String, CaseIterable, Sendable {
  case all
  case needsYou = "needs_you"
  case working

  public var title: String {
    switch self {
    case .all: "All"
    case .needsYou: NeedsYouState.needsYou.label
    case .working: NeedsYouState.working.label
    }
  }
}

/// One pane of the inbox: an agent's, or a terminal's whose harness tells its state.
public struct NeedsYouRow: Equatable, Identifiable, Sendable {
  public let paneId: String
  public let workspaceId: String
  public let workspaceName: String
  public let paneName: String
  public let state: NeedsYouState
  public let summary: String

  public var id: String { paneId }

  public init(
    paneId: String, workspaceId: String, workspaceName: String, paneName: String,
    state: NeedsYouState, summary: String
  ) {
    self.paneId = paneId
    self.workspaceId = workspaceId
    self.workspaceName = workspaceName
    self.paneName = paneName
    self.state = state
    self.summary = summary
  }
}

/// What a row's line is made from: what the pane asks, its phrase and its messages.
public struct NeedsYouLineSource: Sendable {
  public let requestTitle: String?
  public let phrase: String
  public let messages: [TranscriptMessage]

  public init(requestTitle: String?, phrase: String, messages: [TranscriptMessage]) {
    self.requestTitle = requestTitle
    self.phrase = phrase
    self.messages = messages
  }
}

public enum NeedsYouPolicy {
  /// The letter of the picker's shortcut, held with Shift and the command key.
  public static let shortcutKey: Character = "i"

  /// Whether the inbox lists the pane: an agent pane always, a terminal pane while it runs a known
  /// harness that tells its state (section 1.1), and nothing else.
  static func lists(_ pane: Pane) -> Bool {
    switch pane.mode {
    case .agent: return true
    case .terminal:
      if TerminalMessagesPolicy.needsPerson(pane) { return true }
      switch pane.state {
      case .waiting_for_you, .working, .idle: return pane.terminalHarness != nil
      default: return false
      }
    case .editor, .web, .writing: return false
    }
  }

  /// The first rule that holds decides (contract 24, section 1).
  public static func state(
    of paneState: PaneState, hasRequest: Bool, unseen: UnseenTurnOutcome?
  ) -> NeedsYouState {
    if hasRequest || paneState == .waiting_for_you { return .needsYou }
    switch paneState {
    case .dead, .no_signal: return .error
    case .starting, .working, .cancelling, .recovering: return .working
    default: break
    }
    switch unseen {
    case .failure: return .error
    case .reply: return .needsYou
    case nil: return .done
    }
  }

  /// What a turn that ended leaves unseen when no view shows its pane (section 2).
  public static func unseen(after stopReason: TurnStopReason) -> UnseenTurnOutcome? {
    switch stopReason {
    case .cancelled: nil
    case .error: .failure
    default: .reply
    }
  }

  /// What is unseen of a terminal pane once it is `pane`, when `held` was (section 1.1). A terminal
  /// has no event that ends a turn: its work ended when the state went from `working` to `idle`.
  /// `before` is the state it had, `nil` when a snapshot tells the pane, which is no news.
  static func unseen(
    of pane: Pane, before: PaneState?, held: UnseenTurnOutcome?, shown: Bool
  ) -> UnseenTurnOutcome? {
    guard !shown, lists(pane), !pane.state.isTurnRunning else { return nil }
    return before == .working ? .reply : held
  }

  /// The one line of a row (section 3).
  public static func line(of state: NeedsYouState, from source: NeedsYouLineSource) -> String {
    let phrase = source.phrase.trimmingCharacters(in: .whitespacesAndNewlines)
    let reply = lastReplyLine(source.messages)
    let title = source.requestTitle?.trimmingCharacters(in: .whitespacesAndNewlines)
    let lines: [String?] =
      state == .working || state == .error ? [title, phrase, reply] : [title, reply, phrase]
    let chosen = lines.compactMap { $0 }.first { !$0.isEmpty }
    return clipped(chosen ?? state.label)
  }

  /// The last line of the newest reply of the agent that says something, as plain text: a reply is
  /// Markdown, and the row is a line of it, not its asterisks (`contracts/vectors/plain-line.json`).
  static func lastReplyLine(_ messages: [TranscriptMessage]) -> String? {
    for message in messages.reversed() where message.role == .assistant && message.kind == .message
    {
      let line = message.text.split(whereSeparator: \.isNewline).reversed()
        .map { MarkdownReply.plainLine(String($0)) }
        .first { !$0.isEmpty }
      if let line { return line }
    }
    return nil
  }

  static func clipped(_ text: String, to limit: Int = ClientPolicy.capsInboxSummaryChars)
    -> String
  {
    guard text.count > limit else { return text }
    return String(text.prefix(limit - 1)) + "\u{2026}"
  }

  /// The rows in the order the picker lists them: by state, then as they came, which is the
  /// order of the workspaces and of their panes.
  public static func ordered(_ rows: [NeedsYouRow]) -> [NeedsYouRow] {
    let rank = Dictionary(
      uniqueKeysWithValues: NeedsYouState.allCases.enumerated().map { ($1, $0) })
    return rows.enumerated().sorted {
      let (left, right) = (rank[$0.element.state] ?? 0, rank[$1.element.state] ?? 0)
      return left == right ? $0.offset < $1.offset : left < right
    }.map(\.element)
  }

  /// The rows the picker shows for a filter and what the person typed (section 4).
  public static func shown(
    _ rows: [NeedsYouRow], filter: NeedsYouFilter, query: String
  ) -> [NeedsYouRow] {
    let words = query.lowercased().split(whereSeparator: \.isWhitespace).map(String.init)
    return ordered(rows).filter { row in
      switch filter {
      case .all: break
      case .needsYou: if row.state != .needsYou { return false }
      case .working: if row.state != .working { return false }
      }
      let text = "\(row.workspaceName) \(row.paneName) \(row.summary)".lowercased()
      return words.allSatisfy { text.contains($0) }
    }
  }

  /// The row the picker has chosen after `step` rows down (negative: up), stopping at both ends: the
  /// current one when it is listed, else the first. The client clears `current` when the query or
  /// the filter changes, so the first row is chosen then (section 4).
  public static func choice(in ids: [String], from current: String?, step: Int) -> String? {
    guard !ids.isEmpty else { return nil }
    let at = current.flatMap { ids.firstIndex(of: $0) } ?? 0
    return ids[min(max(at + step, 0), ids.count - 1)]
  }

  public static func needsYouCount(_ rows: [NeedsYouRow]) -> Int {
    rows.count { $0.state == .needsYou }
  }
}

extension NeedsYouPolicy {
  /// The rows of the inbox, in the order of the workspaces and of their panes.
  static func rows(
    workspaces: [Workspace], panes: [Pane], states: [String: NeedsYouState],
    view: (String) -> AgentPaneView?
  ) -> [NeedsYouRow] {
    workspaces.flatMap { workspace in
      panes.filter { $0.workspaceId == workspace.workspaceId }.compactMap { pane in
        guard let state = states[pane.paneId] else { return nil }
        let held = view(pane.paneId)
        let source = NeedsYouLineSource(
          requestTitle: held?.permission?.title ?? held?.elicitation?.title
            ?? TerminalMessagesPolicy.attentionLine(for: pane),
          phrase: pane.phrase, messages: held?.messages ?? [])
        return NeedsYouRow(
          paneId: pane.paneId, workspaceId: workspace.workspaceId,
          workspaceName: workspace.name, paneName: pane.name, state: state,
          summary: line(of: state, from: source))
      }
    }
  }
}
