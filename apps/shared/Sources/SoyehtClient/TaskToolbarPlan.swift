/// The controls of the task board's toolbar, in the order they appear.
public enum TaskToolbarItem: Equatable, Sendable {
  case viewToggle, filter, priority, group, dispatch, newTask
}

/// Where the task surface draws its one "New task": the toolbar while the workspace has tasks,
/// and the empty state while it has none. Shared with the desktop client through
/// `contracts/vectors/tasks.json`.
public enum TaskNewTaskPlace: String, Sendable {
  case toolbar, emptyState

  public init(hasTasks: Bool) { self = hasTasks ? .toolbar : .emptyState }
}

/// What the task toolbar keeps as its width runs out. A host tries the densities in order and
/// shows the first that fits (`ViewThatFits`), so no label ever wraps or overlaps its neighbour:
/// 1. every control with its label;
/// 2. the same controls as icons, the view toggle too;
/// 3. the view toggle and "New task" alone: the filter, priority and group chips are only
///    sorting shortcuts and the dispatch menu is also reachable from a task.
///
/// The surface draws one "New task" at a time, where `TaskNewTaskPlace` says.
public enum TaskToolbarDensity: CaseIterable, Sendable {
  case full, icons, minimal

  /// The controls this density draws; `group` shows only in the list view, and `newTask` only
  /// when its place is the toolbar.
  public func items(listMode: Bool, newTask place: TaskNewTaskPlace) -> [TaskToolbarItem] {
    let newTask: [TaskToolbarItem] = place == .toolbar ? [.newTask] : []
    switch self {
    case .full, .icons:
      return [.viewToggle, .filter, .priority] + (listMode ? [.group] : []) + [.dispatch] + newTask
    case .minimal:
      return [.viewToggle] + newTask
    }
  }

  /// Whether a control carries its text beside its icon; "New task" keeps its label at every
  /// density because it is the one action of the toolbar.
  public func showsLabel(of item: TaskToolbarItem) -> Bool {
    switch self {
    case .full: true
    case .icons, .minimal: item == .newTask
    }
  }
}
