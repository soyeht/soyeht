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
  /// The folder of the pane's workspace, which paths are shown against.
  public let root: String?

  public init(
    pane: Pane?, view: AgentPaneView, turnStartedAt: Date?, now: Date, root: String? = nil
  ) {
    self.root = root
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
    let isRunning = context.pane?.state.isTurnRunning ?? false
    if let now = current(
      messages: messages, isRunning: isRunning, latestTool: tools.first, root: context.root)
    {
      items.append(now)
    }
    let history = tools.dropFirst(items.isEmpty ? 0 : 1).prefix(ClientPolicy.capsTickerHistory)
    items += history.map { tool in
      AgentTickerItem(id: "tool-\(tool.toolCallId)", text: Self.describe(tool, root: context.root))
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
  /// nothing about what the agent is doing now, so a new turn starts the ticker clean. What a
  /// subagent does is told under its own row, never as the agent's work.
  static func latestTurn(_ messages: [TranscriptMessage]) -> [TranscriptMessage] {
    let own = messages.reversed().lazy.filter { $0.subagentId == nil }
    return own.prefix { $0.role != .user || $0.kind != .message }.reversed()
  }

  /// The turn's tool calls, newest first, without a failure that a later call of the same
  /// turn has since got past: the retry succeeded, so the header no longer reports it.
  static func liveTools(_ messages: [TranscriptMessage]) -> [ToolCall] {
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

  /// The current activity: the plan step in progress, while the turn runs, and the latest tool call.
  private func current(
    messages: [TranscriptMessage], isRunning: Bool, latestTool: ToolCall?, root: String?
  ) -> AgentTickerItem? {
    var parts: [String] = []
    if isRunning, let plan = messages.last(where: { $0.kind == .plan })?.plan, !plan.isEmpty,
      let step = plan.firstIndex(where: { $0.status == .in_progress })
        ?? plan.firstIndex(where: { $0.status == .pending })
    {
      parts.append(
        "Step \(step + 1)/\(plan.count): \(MarkdownReply.plainLine(plan[step].content))")
    }
    if let tool = latestTool {
      parts.append(Self.describe(tool, root: root))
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

  /// Whether a call of this kind works on the files it names, so it is told by its file. Any
  /// other, a command above all, is told by its title: its location is only where it ran.
  private static func namesItsFile(_ kind: String?) -> Bool {
    switch kind {
    case "read", "edit", "delete", "move": true
    default: false
    }
  }

  private static func said(_ parts: String...) -> String {
    parts.filter { !$0.isEmpty }.joined(separator: " ")
  }

  /// What the call works on, as the header says it: the first line of `named`, its runs of
  /// whitespace as one space, cut at `capsTickerSubjectChars`.
  static func subject(_ tool: ToolCall, root: String? = nil) -> String {
    let line =
      named(tool, root: root).trimmingCharacters(in: .whitespacesAndNewlines)
      .split(whereSeparator: \.isNewline).first ?? ""
    let words = line.split(whereSeparator: \.isWhitespace).joined(separator: " ")
    return NeedsYouPolicy.clipped(words, to: ClientPolicy.capsTickerSubjectChars)
  }

  /// The file name of the call's first location when its kind works on files (or it has no
  /// title), else the title, with the workspace folder taken off its paths as its row does, and
  /// cut to its file name when it is a path (no space, a separator in it).
  private static func named(_ tool: ToolCall, root: String?) -> String {
    let title = tool.title.trimmingCharacters(in: .whitespacesAndNewlines)
    if let location = tool.locations.first, namesItsFile(tool.kind) || title.isEmpty {
      return WorkspaceFolderPolicy.name(of: location.path)
    }
    let isPath =
      !title.isEmpty && title.rangeOfCharacter(from: .whitespacesAndNewlines) == nil
      && title.contains(where: { $0 == "/" || $0 == "\\" })
    if isPath { return WorkspaceFolderPolicy.name(of: title) }
    return ToolRowText(tool: tool, root: root).title.trimmingCharacters(in: .whitespacesAndNewlines)
  }

  /// A call of a kind with words is told with them ("✓ Edited calc.py", "Editing calc.py",
  /// "✕ Editing calc.py failed", "Waiting: Editing calc.py", "Cancelled: Editing calc.py"); any
  /// other with its status.
  static func describe(_ tool: ToolCall, root: String? = nil) -> String {
    let subject = subject(tool, root: root)
    if let words = words(tool.kind) {
      switch tool.status {
      case .completed: return said("\u{2713}", words.done, subject)
      case .failed: return said("\u{2715}", words.now, subject, "failed")
      case .pending: return said("Waiting:", words.now, subject)
      case .in_progress: return said(words.now, subject)
      case .cancelled: return said("Cancelled:", words.now, subject)
      case .unknown: return subject
      }
    }
    // Nothing names the call: its kind does.
    let named = subject.isEmpty ? tool.kind ?? "tool" : subject
    switch tool.status {
    case .pending: return "Waiting: \(named)"
    case .in_progress: return "Running \(named)"
    case .completed: return "Done: \(named)"
    case .failed: return "Failed: \(named)"
    case .cancelled: return "Cancelled: \(named)"
    case .unknown: return named
    }
  }
}

/// When the running turn started, as this device saw it: the engine does not report a turn's
/// start, so the clock notes the moment the active prompt first appeared.
public struct AgentTurnClock: Equatable, Sendable {
  private var promptId: String?
  public private(set) var startedAt: Date?

  public init() {}

  /// Returns whether a turn started since the last look.
  @discardableResult
  public mutating func observe(activePromptId: String?, now: Date) -> Bool {
    guard activePromptId != promptId else { return false }
    promptId = activePromptId
    startedAt = activePromptId == nil ? nil : now
    return activePromptId != nil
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
