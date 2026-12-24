import Testing

@testable import SoyehtClient

@Test func theTaskToolbarGivesUpLabelsThenItsChips() {
  let densities = TaskToolbarDensity.allCases
  #expect(densities == [.full, .icons, .minimal])

  let full = TaskToolbarDensity.full.items(listMode: false, hasTasks: true)
  #expect(full == [.viewToggle, .filter, .priority, .dispatch, .newTask])
  #expect(TaskToolbarDensity.full.items(listMode: true, hasTasks: true).contains(.group))
  #expect(TaskToolbarDensity.icons.items(listMode: false, hasTasks: true) == full)
  #expect(
    TaskToolbarDensity.minimal.items(listMode: true, hasTasks: true) == [.viewToggle, .newTask])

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
      let items = density.items(listMode: listMode, hasTasks: true)
      #expect(items.first == .viewToggle && items.last == .newTask)
    }
  }
}

/// With no task, the empty state offers "New task", so the toolbar draws no second one and keeps
/// its other controls.
@Test func anEmptyTaskListLeavesNewTaskToTheEmptyState() {
  for density in TaskToolbarDensity.allCases {
    for listMode in [false, true] {
      let items = density.items(listMode: listMode, hasTasks: false)
      #expect(!items.contains(.newTask))
      #expect(
        items == density.items(listMode: listMode, hasTasks: true).filter { $0 != .newTask })
    }
  }
}
