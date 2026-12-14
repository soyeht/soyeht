import Foundation
import SoyehtProtocol

/// The rules of a harness race (contract 24, ADR 0185): one prompt, several harnesses side by side,
/// each as a task with its own worktree, until the person keeps one. The cases both clients pass are
/// `contracts/vectors/harness-race.json`.
public enum HarnessRace {
  /// The shared label of a race's panes: `race: ` and the first line of the prompt, cut short.
  public static func label(for prompt: String) -> String {
    let line =
      prompt.split(whereSeparator: \.isNewline)
      .map { $0.split(whereSeparator: \.isWhitespace).joined(separator: " ") }
      .first { !$0.isEmpty } ?? ""
    let short =
      line.count > ClientPolicy.racePromptChars
      ? line.prefix(ClientPolicy.racePromptChars - 1).trimmingCharacters(in: .whitespaces) + "…"
      : line
    return ClientPolicy.raceLabelPrefix + short
  }

  /// A race pane's name: the shared label, then the harness it runs.
  public static func title(label: String, harness: String) -> String {
    label + ClientPolicy.raceTitleSeparator + harness
  }

  /// The harnesses a race can start: the installed ones that are ready, as the harness picker
  /// lists them, in the picker's order.
  public static func candidates(_ harnesses: [HarnessInfo]) -> [HarnessInfo] {
    HarnessPickerModel.layout(harnesses).sections.first { $0.group == .ready }?.items ?? []
  }

  /// A race needs a prompt and between the least and the most harnesses.
  public static func canStart(prompt: String, selected: Int) -> Bool {
    !prompt.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
      && (ClientPolicy.raceMinHarnesses...ClientPolicy.raceMaxHarnesses).contains(selected)
  }

  /// What keeping one pane of a race does to the others.
  public struct KeepPlan: Equatable, Sendable {
    public let raceId: String
    public let workspaceId: String
    public let keptTaskId: String
    /// The other tasks of the race: each is cancelled, and its pane, when it has one, closed.
    public let others: [Other]

    public struct Other: Equatable, Sendable {
      public let taskId: String
      public let paneId: String?
    }

    public var cancelTaskIds: [String] { others.map(\.taskId) }
    public var closePaneIds: [String] { others.compactMap(\.paneId) }

    public var confirmTitle: String {
      let others = self.others.count
      return others == 1
        ? "Keep this one and close the other pane?"
        : "Keep this one and close the other \(others) panes?"
    }

    public var confirmDetail: String {
      "Their tasks are cancelled. Their worktrees and branches stay on disk."
    }
  }

  /// The plan for keeping the race pane `paneId`, or none when it is not a pane of a race that
  /// still has another open one.
  public static func keepPlan(tasks: [TaskRecord], keeping paneId: String) -> KeepPlan? {
    guard
      let kept = tasks.first(where: { $0.ownerPaneId == paneId && $0.raceId != nil && isOpen($0) }),
      let raceId = kept.raceId
    else { return nil }
    let others = tasks.filter {
      $0.raceId == raceId && $0.workspaceId == kept.workspaceId && $0.taskId != kept.taskId
        && isOpen($0)
    }
    guard !others.isEmpty else { return nil }
    return KeepPlan(
      raceId: raceId, workspaceId: kept.workspaceId, keptTaskId: kept.taskId,
      others: others.map { KeepPlan.Other(taskId: $0.taskId, paneId: $0.ownerPaneId) })
  }

  private static func isOpen(_ task: TaskRecord) -> Bool {
    task.state != .completed && task.state != .cancelled
  }
}
