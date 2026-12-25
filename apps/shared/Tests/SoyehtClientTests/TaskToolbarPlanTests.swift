import Testing

@testable import SoyehtClient

@Test func theTaskToolbarGivesUpLabelsThenItsChips() {
  let densities = TaskToolbarDensity.allCases
  #expect(densities == [.full, .icons, .minimal])

  let full = TaskToolbarDensity.full.items(listMode: false, newTask: .toolbar)
  #expect(full == [.viewToggle, .filter, .priority, .dispatch, .newTask])
  #expect(TaskToolbarDensity.full.items(listMode: true, newTask: .toolbar).contains(.group))
  #expect(TaskToolbarDensity.icons.items(listMode: false, newTask: .toolbar) == full)
  #expect(
    TaskToolbarDensity.minimal.items(listMode: true, newTask: .toolbar) == [.viewToggle, .newTask])

  #expect(full.allSatisfy { TaskToolbarDensity.full.showsLabel(of: $0) })
  #expect(TaskToolbarDensity.icons.showsLabel(of: .newTask))
  #expect(!TaskToolbarDensity.icons.showsLabel(of: .filter))
  #expect(!TaskToolbarDensity.minimal.showsLabel(of: .viewToggle))
}

/// "New task" is the one action: every density keeps it while there are tasks, and none drops the
/// view toggle.
@Test func everyTaskToolbarDensityKeepsTheViewToggleAndNewTask() {
  for density in TaskToolbarDensity.allCases {
    for listMode in [false, true] {
      let items = density.items(listMode: listMode, newTask: .toolbar)
      #expect(items.first == .viewToggle && items.last == .newTask)
    }
  }
}

/// One value places "New task": with no task it is the empty state's, so the toolbar draws no
/// second one and keeps its other controls.
@Test func anEmptyTaskListLeavesNewTaskToTheEmptyState() {
  #expect(TaskNewTaskPlace(hasTasks: false) == .emptyState)
  #expect(TaskNewTaskPlace(hasTasks: true) == .toolbar)
  for density in TaskToolbarDensity.allCases {
    for listMode in [false, true] {
      let items = density.items(listMode: listMode, newTask: .emptyState)
      #expect(!items.contains(.newTask))
      #expect(
        items == density.items(listMode: listMode, newTask: .toolbar).filter { $0 != .newTask })
    }
  }
}
