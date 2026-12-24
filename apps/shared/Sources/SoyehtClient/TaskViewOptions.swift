import SoyehtProtocol

/// How the task list groups its rows.
public enum TaskGrouping: String, CaseIterable, Sendable {
  case state, priority, owner
}

/// One group of the task list: its title and its rows in order.
public struct TaskSection: Identifiable, Sendable {
  public let id: String
  public let title: String
  public let tasks: [TaskRecord]
}

/// What the task toolbar's chips choose: which states and priorities show, and how the list groups
/// its rows. It is a view over the tasks the client already holds; nothing goes to the engine.
public struct TaskViewOptions: Equatable, Sendable {
  /// The one state that shows; `nil` shows every state.
  public var state: TaskState?
  /// The one priority that shows; `nil` shows every priority.
  public var priority: TaskPriority?
  public var grouping: TaskGrouping

  public init(
    state: TaskState? = nil, priority: TaskPriority? = nil, grouping: TaskGrouping = .state
  ) {
    self.state = state
    self.priority = priority
    self.grouping = grouping
  }

  public var isFiltering: Bool { state != nil || priority != nil }

  /// Drops the filters and keeps the grouping.
  public mutating func clearFilters() {
    state = nil
    priority = nil
  }

  /// The tasks that pass both filters, in the order given.
  public func shown(_ tasks: [TaskRecord]) -> [TaskRecord] {
    tasks.filter {
      (state == nil || $0.state == state) && (priority == nil || $0.priority == priority)
    }
  }

  /// The board's columns: the chosen state's alone, else the board's usual ones.
  public func boardStates(_ tasks: [TaskRecord]) -> [TaskState] {
    state.map { [$0] } ?? TaskPresentation.boardStates(shown(tasks))
  }

  /// The list's groups that have rows. `ownerName` names the pane that owns a task.
  public func groups(
    _ tasks: [TaskRecord], ownerName: (TaskRecord) -> String?
  ) -> [TaskSection] {
    let shown = shown(tasks)
    func group(_ id: String, _ title: String, where belongs: (TaskRecord) -> Bool) -> TaskSection? {
      let rows = shown.filter(belongs).sorted(by: TaskPresentation.listPrecedes)
      return rows.isEmpty ? nil : TaskSection(id: id, title: title, tasks: rows)
    }
    switch grouping {
    case .state:
      return TaskPresentation.listStates(shown).compactMap { value in
        group(value.rawValue, TaskPresentation.title(value)) { $0.state == value }
      }
    case .priority:
      return TaskPresentation.priorities.compactMap { value in
        group(value.rawValue, TaskPresentation.title(value)) { $0.priority == value }
      }
    case .owner:
      var names: [String: String] = [:]
      for task in shown {
        if let owner = task.ownerPaneId { names[owner] = ownerName(task) ?? owner }
      }
      // By name, then by pane, so two panes of one name keep their order; the unowned last.
      let owners = names.sorted { ($0.value, $0.key) < ($1.value, $1.key) }
      let owned = owners.compactMap { owner, name in
        group(owner, name) { $0.ownerPaneId == owner }
      }
      return owned + [group("", "No owner") { $0.ownerPaneId == nil }].compactMap { $0 }
    }
  }

  /// "Showing 3 of 10 tasks" while a filter is on, so hidden tasks are never silent.
  public func filterNotice(_ tasks: [TaskRecord]) -> String? {
    isFiltering && !tasks.isEmpty ? "Showing \(shown(tasks).count) of \(tasks.count) tasks" : nil
  }

  /// The words on the filter chip and in its menu.
  public var stateChipTitle: String {
    state.map { "Filter: \(TaskPresentation.title($0))" } ?? "Filter"
  }

  public var priorityChipTitle: String {
    priority.map { "Priority: \(TaskPresentation.title($0))" } ?? "Priority"
  }

  public var groupChipTitle: String { "Group: \(Self.word(grouping))" }

  /// The way to drop the filters, beside the line that says what they hide.
  public static let clearFiltersTitle = "Clear filters"

  public static func title(_ state: TaskState?) -> String {
    state.map(TaskPresentation.title) ?? "All states"
  }

  public static func title(_ priority: TaskPriority?) -> String {
    priority.map(TaskPresentation.title) ?? "All priorities"
  }

  public static func title(_ grouping: TaskGrouping) -> String { "By \(word(grouping))" }

  /// A grouping in the words of the chip and of its menu.
  private static func word(_ grouping: TaskGrouping) -> String {
    switch grouping {
    case .state: "state"
    case .priority: "priority"
    case .owner: "owner"
    }
  }
}
