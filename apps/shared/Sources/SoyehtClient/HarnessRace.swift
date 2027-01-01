import Foundation
import SoyehtProtocol

/// The rules of a harness race (contract 30, ADR 0185): one prompt, several harnesses side by side,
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
  /// lists them, in the picker's order. One whose package a person must accept first is not among
  /// them: a race does not ask.
  public static func candidates(_ harnesses: [HarnessInfo]) -> [HarnessInfo] {
    let ready =
      HarnessPickerModel.layout(harnesses).sections.first { $0.group == .ready }?.items ?? []
    return ready.filter { harness in
      HarnessPickerModel.setupState(for: harness) == .ready
        || harness.package == nil || harness.packageLocked == true
    }
  }

  /// The chosen harnesses that are still ready, in the order of `candidates`.
  public static func selected(
    _ chosen: Set<String>, among candidates: [HarnessInfo]
  ) -> [HarnessInfo] {
    candidates.filter { chosen.contains($0.id) }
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

    var kept: TaskKey { key(of: keptTaskId) }
    var cancelled: [TaskKey] { others.map { key(of: $0.taskId) } }

    func key(of taskId: String) -> TaskKey { TaskKey(workspaceId: workspaceId, taskId: taskId) }

    public var closePaneIds: [String] { others.compactMap(\.paneId) }

    /// The question names what the person sees go: the panes that close, or, when none has a
    /// pane, the tasks that are cancelled.
    public var confirmTitle: String {
      let panes = closePaneIds.count
      if panes > 0 {
        return panes == 1
          ? "Keep this one and close the other pane?"
          : "Keep this one and close the other \(panes) panes?"
      }
      return others.count == 1
        ? "Keep this one and cancel the other task?"
        : "Keep this one and cancel the other \(others.count) tasks?"
    }

    public var confirmDetail: String {
      "Their tasks are cancelled. Their worktrees and branches stay on disk."
    }
  }

  /// The open tasks of the races, found once whenever the tasks change, so a header asks in one
  /// lookup whether its pane is in a race.
  struct Index: Sendable {
    private var raceOfPane: [String: String] = [:]
    private var openByRace: [String: [TaskRecord]] = [:]

    init(_ tasks: [TaskRecord] = []) {
      for task in tasks where isOpen(task) {
        guard let raceId = task.raceId else { continue }
        openByRace[raceId, default: []].append(task)
        if let pane = task.ownerPaneId { raceOfPane[pane] = raceId }
      }
    }

    /// The plan for keeping the race pane `paneId`, or none when it is not a pane of a race that
    /// still has another open task.
    func keepPlan(keeping paneId: String) -> KeepPlan? {
      guard
        let raceId = raceOfPane[paneId],
        let group = openByRace[raceId],
        let kept = group.first(where: { $0.ownerPaneId == paneId })
      else { return nil }
      let others = group.filter {
        $0.workspaceId == kept.workspaceId && $0.taskId != kept.taskId
      }
      guard !others.isEmpty else { return nil }
      return KeepPlan(
        raceId: raceId, workspaceId: kept.workspaceId, keptTaskId: kept.taskId,
        others: others.map { KeepPlan.Other(taskId: $0.taskId, paneId: $0.ownerPaneId) })
    }
  }

}

private func isOpen(_ task: TaskRecord) -> Bool {
  task.state != .completed && task.state != .cancelled
}
