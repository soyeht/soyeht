import SoyehtClient
import SoyehtProtocol
import SwiftUI

enum TaskViewMode: String, CaseIterable {
  case board = "Board"
  case list = "List"
}

private struct SelectedTask: Identifiable {
  let key: TaskKey
  var id: TaskKey { key }
}

private struct NewTaskTarget: Identifiable {
  let id: String
}

struct TaskWorkspaceView: View {
  @Bindable var client: EngineClient
  let workspaceId: String
  let onOpenPane: (String) -> Void
  let onClose: () -> Void
  @State private var mode = TaskViewMode.board
  @State private var options = TaskViewOptions()
  @State private var newTaskTarget: NewTaskTarget?
  @State private var showAttention = false
  @State private var selectedTask: SelectedTask?

  private var tasks: [TaskRecord] { client.tasks(in: workspaceId) }
  private var attention: [AttentionItem] { client.attention(in: workspaceId) }
  private var newTaskPlace: TaskNewTaskPlace { TaskNewTaskPlace(hasTasks: !tasks.isEmpty) }

  var body: some View {
    VStack(alignment: .leading, spacing: MacTheme.Space.x8) {
      paneHeader
      VStack(alignment: .leading, spacing: MacTheme.Space.x14) {
        toolbar
        if let notice = options.filterNotice(tasks) { filterNotice(notice) }
        if newTaskPlace == .emptyState {
          emptyState
        } else if mode == .board {
          TaskBoard(
            client: client, workspaceId: workspaceId, tasks: options.shown(tasks),
            states: options.boardStates(tasks), open: openTask)
        } else {
          TaskList(
            client: client, groups: options.groups(tasks) { client.ownerName(of: $0) },
            open: openTask)
        }
      }
      .padding(EdgeInsets(top: 14, leading: 16, bottom: 14, trailing: 16))
      .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
      .background(MacTheme.face, in: RoundedRectangle(cornerRadius: MacTheme.Radius.control))
    }
    .padding(MacTheme.Space.x10)
    .frame(maxWidth: .infinity, maxHeight: .infinity)
    .paneShell()
    .padding(EdgeInsets(top: 8, leading: 6, bottom: 6, trailing: 6))
    .appSheet(item: $newTaskTarget) { target in
      NewTaskSheet(client: client, workspaceId: target.id) {
        newTaskTarget = nil
      }
    }
    .appSheet(item: $selectedTask) { selection in
      TaskDetailSheet(
        client: client, workspaceId: selection.key.workspaceId, taskId: selection.key.taskId
      ) {
        selectedTask = nil
      }
    }
    .onAppear { client.refreshTasks(workspaceId) }
    .onChange(of: workspaceId) { _, next in
      options.clearFilters()
      selectedTask = nil
      showAttention = false
      client.refreshTasks(next)
    }
  }

  private var paneHeader: some View {
    HStack(spacing: MacTheme.Space.x7) {
      Image(systemName: "checklist").font(
        .system(size: MacTheme.TypeScale.caption, weight: .semibold))
      Text("tasks · \(workspaceName)")
        .font(MacTheme.mono(MacTheme.TypeScale.small, weight: .bold))
        .lineLimit(1).truncationMode(.tail).layoutPriority(2)
      Spacer(minLength: MacTheme.Space.x6)
      Button {
        showAttention.toggle()
      } label: {
        Text(summary).font(MacTheme.mono(MacTheme.TypeScale.small, weight: .medium))
          .lineLimit(1).truncationMode(.tail)
      }
      .popover(isPresented: $showAttention, arrowEdge: .bottom) {
        AttentionPopover(
          items: attention, workspaceId: workspaceId, openPane: openAttentionPane)
      }
      Button {
        mode = .board
      } label: {
        Image(systemName: "rectangle.split.2x1")
      }
      .help("Board").accessibilityLabel("Board")
      Button {
        mode = .list
      } label: {
        Image(systemName: "rectangle.split.1x2")
      }
      .help("List").accessibilityLabel("List")
      Button(action: onClose) {
        Image(systemName: "xmark")
      }
      .help("Close tasks").accessibilityLabel("Close tasks")
    }
    .font(.system(size: MacTheme.TypeScale.label, weight: .medium)).foregroundStyle(
      MacTheme.secondary
    )
    .padding(.horizontal, MacTheme.Space.x12).padding(.vertical, MacTheme.Space.x6)
    .background(MacTheme.well, in: Capsule())
  }

  /// The first density of `TaskToolbarDensity` that fits the width: labels give way to icons,
  /// then the chips go, so nothing wraps or overlaps.
  private var toolbar: some View {
    ViewThatFits(in: .horizontal) {
      ForEach(TaskToolbarDensity.allCases, id: \.self) { toolbar(density: $0) }
    }.frame(maxWidth: .infinity, minHeight: DesignTokens.Layout.taskToolbarHeight)
  }

  private func toolbar(density: TaskToolbarDensity) -> some View {
    HStack(spacing: MacTheme.Space.x12) {
      ForEach(density.items(listMode: mode == .list, newTask: newTaskPlace), id: \.self) { item in
        switch item {
        case .viewToggle:
          TaskViewToggle(mode: $mode, showsLabels: density.showsLabel(of: item))
          Spacer(minLength: 0)
        case .filter:
          chip(
            options.stateChipTitle, icon: "line.3.horizontal.decrease",
            showsTitle: density.showsLabel(of: item),
            values: [nil] + TaskState.allCases.map(Optional.some), chosen: options.state,
            name: TaskViewOptions.title, pick: { options.state = $0 })
        case .priority:
          chip(
            options.priorityChipTitle, icon: "flag", showsTitle: density.showsLabel(of: item),
            values: [nil] + TaskPresentation.priorities.map(Optional.some),
            chosen: options.priority, name: TaskViewOptions.title,
            pick: { options.priority = $0 })
        case .group:
          chip(
            options.groupChipTitle, icon: "rectangle.3.group",
            showsTitle: density.showsLabel(of: item), values: TaskGrouping.allCases,
            chosen: options.grouping, name: TaskViewOptions.title,
            pick: { options.grouping = $0 })
        case .dispatch:
          Spacer(minLength: 0)
          dispatchMenu(showsTitle: density.showsLabel(of: item))
        case .newTask:
          newTaskButton
        }
      }
    }
  }

  /// A toolbar chip and the flat menu of its values, the chosen one checked.
  private func chip<Value: Equatable>(
    _ title: String, icon: String, showsTitle: Bool, values: [Value], chosen: Value,
    name: @escaping (Value) -> String, pick: @escaping (Value) -> Void
  ) -> some View {
    FloatingMenuPopover {
      TaskToolbarLabel(title, icon: icon, showsTitle: showsTitle)
    } choices: { dismiss in
      values.map { value in
        FloatingMenuChoice(name(value), selected: value == chosen) {
          pick(value)
          dismiss()
        }
      }
    }
    .accessibilityLabel(title)
  }

  /// What stands under the toolbar while a filter hides tasks, whatever chips the width keeps.
  private func filterNotice(_ text: String) -> some View {
    HStack(spacing: MacTheme.Space.x8) {
      Text(text).font(MacTheme.ui(MacTheme.TypeScale.caption, weight: .semibold))
        .foregroundStyle(MacTheme.secondary)
      Button(TaskViewOptions.clearFiltersTitle) { options.clearFilters() }
        .buttonStyle(.paneSecondary)
    }
  }

  /// The one primary of the surface (`TaskNewTaskPlace` says where it goes).
  private var newTaskButton: some View {
    Button {
      newTaskTarget = NewTaskTarget(id: workspaceId)
    } label: {
      Label("New task", systemImage: "plus")
    }
    .buttonStyle(.panePrimary).fixedSize().disabled(!client.connected)
  }

  private var emptyState: some View {
    ContentUnavailableView {
      Label(TaskPresentation.emptyTitle, systemImage: "checklist")
    } description: {
      Text(TaskPresentation.emptyDetail)
    } actions: {
      newTaskButton
    }.font(MacTheme.ui(MacTheme.TypeScale.body))
      .frame(maxWidth: .infinity, maxHeight: .infinity)
  }

  private var summary: String {
    TaskPresentation.summary(tasks: tasks, attention: attention.count)
  }

  private var workspaceName: String {
    client.workspaces.first { $0.workspaceId == workspaceId }?.name ?? "Workspace"
  }

  private func dispatchMenu(showsTitle: Bool) -> some View {
    Menu {
      let ready = TaskPresentation.readyToDispatch(tasks)
      if ready.isEmpty {
        Text(TaskPresentation.noTaskReady)
      } else {
        ForEach(ready, id: \.taskId) { task in
          Button(TaskPresentation.dispatchLabel(task)) { client.dispatchTask(task) }
            .disabled(client.isTaskInFlight(task))
        }
      }
    } label: {
      TaskToolbarLabel("Dispatch", icon: "paperplane", showsTitle: showsTitle)
    }.menuIndicator(.hidden).buttonStyle(.plain).fixedSize().disabled(!client.connected)
      .accessibilityLabel("Dispatch")
  }

  private func openTask(_ task: TaskRecord) {
    client.refreshTask(workspaceId: task.workspaceId, taskId: task.taskId)
    selectedTask = SelectedTask(key: TaskKey(task))
  }

  private func openAttentionPane(_ paneId: String) {
    showAttention = false
    onOpenPane(paneId)
  }
}
