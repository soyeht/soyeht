import Foundation
import SoyehtProtocol

/// One entry of the pane header's ticker, newest first. `time` is drawn in the mono face.
public struct AgentTickerItem: Equatable, Sendable, Identifiable {
  public let id: String
  public let text: String
  public let time: String?

  public init(id: String, text: String, time: String? = nil) {
    self.id = id
    self.text = text
    self.time = time
  }
}

/// What the ticker knows about a pane at one moment.
public struct AgentTickerContext: Sendable {
  public let pane: Pane?
  public let view: AgentPaneView
  /// When the running turn started, as this device saw it.
  public let turnStartedAt: Date?
  public let now: Date

  public init(pane: Pane?, view: AgentPaneView, turnStartedAt: Date?, now: Date) {
    self.pane = pane
    self.view = view
    self.turnStartedAt = turnStartedAt
    self.now = now
  }
}

/// The ticker's content: entries newest first, and the running turn's elapsed time, which
/// the header shows apart so the rolling line does not restart every second.
public struct AgentTickerSnapshot: Equatable, Sendable {
  public let items: [AgentTickerItem]
  public let elapsed: String?

  public init(items: [AgentTickerItem], elapsed: String?) {
    self.items = items
    self.elapsed = elapsed
  }
}

/// Feeds the pane header's one-line "what is happening" ticker. Today the ACP source reads
/// the session; a summarizer can conform later and the header needs no change.
public protocol AgentTickerSource: Sendable {
  func snapshot(for context: AgentTickerContext) -> AgentTickerSnapshot
}

/// The ticker from ACP data the engine already has: the session title, the plan step in
/// progress, the latest tool calls with their status and the running turn's elapsed time.
public struct AgentACPTickerSource: AgentTickerSource {
  public init() {}

  public func snapshot(for context: AgentTickerContext) -> AgentTickerSnapshot {
    let messages = Self.latestTurn(context.view.messages)
    var items: [AgentTickerItem] = []
    let tools = Self.liveTools(messages)
    if let now = current(messages: messages, latestTool: tools.first) {
      items.append(now)
    }
    let history = tools.dropFirst(items.isEmpty ? 0 : 1).prefix(ClientPolicy.capsTickerHistory)
    items += history.map { tool in
      AgentTickerItem(id: "tool-\(tool.toolCallId)", text: Self.describe(tool))
    }
    // The title is the agent's own words, in Markdown like its replies.
    if let title = context.pane?.title.map(MarkdownReply.plainLine), !title.isEmpty {
      items.append(AgentTickerItem(id: "title", text: title))
    }
    // An entry that an earlier one already says is left out.
    var told = Set<String>()
    items = items.filter { told.insert($0.text).inserted }
    return AgentTickerSnapshot(items: items, elapsed: elapsed(context))
  }

  /// The messages since the person's last prompt. An earlier turn's tool calls and plan say
  /// nothing about what the agent is doing now, so a new turn starts the ticker clean.
  static func latestTurn(_ messages: [TranscriptMessage]) -> ArraySlice<TranscriptMessage> {
    let start = messages.lastIndex { $0.role == .user && $0.kind == .message }
    return messages[(start.map { $0 + 1 } ?? messages.startIndex)...]
  }

  /// The turn's tool calls, newest first, without a failure that a later call of the same
  /// turn has since got past: the retry succeeded, so the header no longer reports it.
  static func liveTools(_ messages: ArraySlice<TranscriptMessage>) -> [ToolCall] {
    var recovered = false
    var tools: [ToolCall] = []
    for tool in messages.reversed().compactMap(\.tool) {
      if tool.status == .failed, recovered { continue }
      if tool.status == .completed { recovered = true }
      tools.append(tool)
    }
    return tools
  }

  private func elapsed(_ context: AgentTickerContext) -> String? {
    guard let pane = context.pane, pane.state.isTurnRunning,
      let start = context.turnStartedAt
    else { return nil }
    return AgentElapsedText.text(seconds: max(0, Int(context.now.timeIntervalSince(start))))
  }

  /// The current activity: the plan step in progress and the latest tool call.
  private func current(messages: ArraySlice<TranscriptMessage>, latestTool: ToolCall?)
    -> AgentTickerItem?
  {
    var parts: [String] = []
    if let plan = messages.last(where: { $0.kind == .plan })?.plan, !plan.isEmpty,
      let step = plan.firstIndex(where: { $0.status == .in_progress })
        ?? plan.firstIndex(where: { $0.status == .pending })
    {
      parts.append(
        "Step \(step + 1)/\(plan.count): \(MarkdownReply.plainLine(plan[step].content))")
    }
    if let tool = latestTool {
      parts.append(Self.describe(tool))
    }
    guard !parts.isEmpty else { return nil }
    return AgentTickerItem(id: "now", text: parts.joined(separator: " · "))
  }

  /// How a kind of tool call is told: under way ("Editing") and done ("Edited").
  private static func words(_ kind: String?) -> (now: String, done: String)? {
    switch kind {
    case "read": ("Reading", "Read")
    case "edit": ("Editing", "Edited")
    case "delete": ("Deleting", "Deleted")
    case "move": ("Moving", "Moved")
    case "search": ("Searching", "Searched")
    case "execute": ("Running", "Ran")
    case "fetch": ("Fetching", "Fetched")
    default: nil
    }
  }

  private static func fileName(_ path: String) -> String {
    let trimmed = path.trimmingCharacters(in: CharacterSet(charactersIn: "/\\"))
    return trimmed.split(whereSeparator: { $0 == "/" || $0 == "\\" }).last.map(String.init)
      ?? path
  }

  /// What the call works on: the file name of its first location, else the title as it is, cut
  /// to its file name when it is a path (no space, a separator in it).
  static func subject(_ tool: ToolCall) -> String {
    if let location = tool.locations.first { return fileName(location.path) }
    let title = tool.title.trimmingCharacters(in: .whitespacesAndNewlines)
    let isPath =
      !title.isEmpty && title.rangeOfCharacter(from: .whitespacesAndNewlines) == nil
      && title.contains(where: { $0 == "/" || $0 == "\\" })
    return isPath ? fileName(title) : title
  }

  /// A call of a kind with words is told with them ("✓ Edited calc.py", "Editing calc.py",
  /// "✕ Editing calc.py failed", "Waiting: Editing calc.py"); any other with its status.
  static func describe(_ tool: ToolCall) -> String {
    let subject = subject(tool)
    if let words = words(tool.kind) {
      switch tool.status {
      case .completed: return "\u{2713} \(words.done) \(subject)"
      case .failed: return "\u{2715} \(words.now) \(subject) failed"
      case .pending: return "Waiting: \(words.now) \(subject)"
      case .in_progress: return "\(words.now) \(subject)"
      case .unknown: return subject
      }
    }
    switch tool.status {
    case .pending: return "Waiting: \(subject)"
    case .in_progress: return "Running \(subject)"
    case .completed: return "Done: \(subject)"
    case .failed: return "Failed: \(subject)"
    case .unknown: return subject
    }
  }
}

/// When the running turn started, as this device saw it: the engine does not report a turn's
/// start, so the clock notes the moment the active prompt first appeared.
public struct AgentTurnClock: Equatable, Sendable {
  private var promptId: String?
  public private(set) var startedAt: Date?

  public init() {}

  public mutating func observe(activePromptId: String?, now: Date) {
    guard activePromptId != promptId else { return }
    promptId = activePromptId
    startedAt = activePromptId == nil ? nil : now
  }
}

/// The status word at the header's trailing edge, and whether it asks for the person.
public enum AgentHeaderStatus {
  /// `asking`: a permission or a question is open (`AgentPaneStore.isAsking`), which a header
  /// follows without following the pane's transcript.
  public static func needsYou(state: PaneState?, asking: Bool) -> Bool {
    state == .waiting_for_you || asking
  }
}
