import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// The tasks of `contracts/vectors/tasks.json`, in the order the file holds them.
private func held() throws -> [TaskRecord] {
  try (ContractVector.load("tasks")["tasks"].array ?? []).map { try $0.decoded(TaskRecord.self) }
}

private func ids(_ tasks: [TaskRecord]) -> [String] { tasks.map(\.taskId) }

private func ownerName(_ task: TaskRecord) -> String? {
  task.ownerPaneId.map { $0.capitalized }
}

private func rows(_ groups: [TaskSection]) -> [String: [String]] {
  Dictionary(uniqueKeysWithValues: groups.map { ($0.title, ids($0.tasks)) })
}

@Test func theStateAndPriorityFiltersKeepOnlyWhatPassesBoth() throws {
  let tasks = try held()
  var options = TaskViewOptions()
  #expect(!options.isFiltering)
  #expect(ids(options.shown(tasks)) == ids(tasks))
  #expect(options.filterNotice(tasks) == nil)

  options.state = .todo
  #expect(ids(options.shown(tasks)) == ["WS-6", "WS-7", "WS-8"])
  options.priority = .high
  #expect(ids(options.shown(tasks)) == ["WS-6"])
  #expect(options.filterNotice(tasks) == "Showing 1 of 10 tasks")
  #expect(options.stateChipTitle == "Filter: To do")
  #expect(options.priorityChipTitle == "Priority: High")

  options.state = nil
  #expect(ids(options.shown(tasks)) == ["WS-6", "WS-5", "WS-1"])

  options.grouping = .owner
  options.clearFilters()
  #expect(!options.isFiltering)
  #expect(options.grouping == .owner)
}

@Test func aFilteredStateIsTheBoardsOneColumn() throws {
  let tasks = try held()
  #expect(
    TaskViewOptions().boardStates(tasks)
      == [.todo, .in_progress, .in_review, .completed, .cancelled])
  #expect(TaskViewOptions(state: .in_review).boardStates(tasks) == [.in_review])
  // A priority filter leaves the columns, and drops the cancelled one when it holds nothing.
  #expect(
    TaskViewOptions(priority: .urgent).boardStates(tasks)
      == [.todo, .in_progress, .in_review, .completed])
}

@Test func theListGroupsByStateByPriorityOrByOwner() throws {
  let tasks = try held()
  let byState = TaskViewOptions().groups(tasks, ownerName: ownerName)
  #expect(
    byState.map(\.title) == ["In progress", "In review", "To do", "Completed", "Cancelled"])
  #expect(rows(byState)["In progress"] == ["WS-9", "WS-5"])

  let byPriority = TaskViewOptions(grouping: .priority).groups(tasks, ownerName: ownerName)
  #expect(byPriority.map(\.title) == ["Urgent", "High", "Medium", "Low"])
  #expect(rows(byPriority)["High"] == ["WS-1", "WS-5", "WS-6"])

  let byOwner = TaskViewOptions(grouping: .owner).groups(tasks, ownerName: ownerName)
  #expect(byOwner.map(\.title) == ["Aria", "Victoria", "No owner"])
  #expect(rows(byOwner)["Victoria"] == ["WS-5", "WS-4"])
  #expect(byOwner.flatMap(\.tasks).count == tasks.count)
}

@Test func aFilterThatMatchesNothingHasNoGroupsAndSaysSo() throws {
  let tasks = try held()
  let options = TaskViewOptions(state: .cancelled, priority: .urgent, grouping: .priority)
  #expect(options.groups(tasks, ownerName: ownerName).isEmpty)
  #expect(options.boardStates(tasks) == [.cancelled])
  #expect(options.filterNotice(tasks) == "Showing 0 of 10 tasks")
  #expect(options.filterNotice([]) == nil)
}

@Test func theGroupChipAndItsMenuSayAGroupingInWords() {
  #expect(
    TaskGrouping.allCases.map { TaskViewOptions(grouping: $0).groupChipTitle }
      == ["Group: state", "Group: priority", "Group: owner"])
  #expect(
    TaskGrouping.allCases.map { TaskViewOptions.title($0) }
      == ["By state", "By priority", "By owner"])
}
