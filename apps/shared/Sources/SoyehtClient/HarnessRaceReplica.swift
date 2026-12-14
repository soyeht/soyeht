import Foundation
import SoyehtProtocol

/// How a race started: the panes that opened, and the harnesses that could not start.
public struct HarnessRaceStart: Sendable {
  public var paneIds: [String] = []
  public var failures: [(harness: String, reason: String)] = []

  public init() {}

  /// What the person is told when a harness did not start, or none when every one did.
  public var failureText: String? {
    guard !failures.isEmpty else { return nil }
    return failures.map { "\($0.harness): \($0.reason)" }.joined(separator: "\n")
  }
}

extension EngineClient {
  /// Starts `prompt` on each of `harnesses` side by side: one task for each, with its own
  /// worktree, dispatched to a pane of its own. A harness that cannot start does not stop the
  /// others.
  public func startRace(
    workspaceId: String, prompt: String, harnesses: [HarnessInfo]
  ) async -> HarnessRaceStart {
    let label = HarnessRace.label(for: prompt)
    let raceId = UUID().uuidString
    var start = HarnessRaceStart()
    for harness in harnesses {
      do {
        let result = try await createTask(
          workspaceId: workspaceId, title: HarnessRace.title(label: label, harness: harness.name),
          description: prompt, howToVerify: nil, mustNotChange: ClientPolicy.raceMustNotChange,
          executor: TaskExecutor(workspaceDefault: false, harness: harness.id),
          priority: .medium, createWorktree: true, dependencies: [], dispatch: true,
          raceId: raceId)
        if let paneId = result.paneId { start.paneIds.append(paneId) }
      } catch {
        start.failures.append((harness.name, error.localizedDescription))
      }
    }
    return start
  }

  /// The plan for keeping the race pane `paneId`, when it is one with another open pane.
  public func raceKeepPlan(for paneId: String) -> HarnessRace.KeepPlan? {
    HarnessRace.keepPlan(tasks: tasks, keeping: paneId)
  }

  /// Keeps one pane of a race: the other tasks are cancelled and their panes closed. A task that
  /// cannot be cancelled keeps its pane, so nothing is closed under work that still counts.
  public func keepRacePane(_ plan: HarnessRace.KeepPlan) async {
    for other in plan.others {
      do {
        let result = try await mutation(
          .taskMove,
          TaskMoveParams(
            workspaceId: plan.workspaceId, taskId: other.taskId, state: .cancelled,
            reason: ClientPolicy.raceCancelReason, idempotencyKey: UUID().uuidString)
        ).decoded(TaskMoveResult.self)
        upsertTask(result.task)
        if let paneId = other.paneId {
          _ = try await mutation(
            .paneClose, PaneCloseParams(paneId: paneId, idempotencyKey: UUID().uuidString))
        }
      } catch {
        problem = error.localizedDescription
      }
    }
  }
}
