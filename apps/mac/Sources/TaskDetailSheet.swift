import SoyehtClient
import SoyehtProtocol
import SwiftUI

/// The small close control of the two task sheets.
struct TaskSheetCloseButton: View {
  let action: () -> Void

  var body: some View {
    Button(action: action) {
      Image(systemName: "xmark").font(.system(size: MacTheme.TypeScale.label, weight: .medium))
        .foregroundStyle(MacTheme.muted)
    }.buttonStyle(.plain).accessibilityLabel("Close")
  }
}

struct TaskDetailSheet: View {
  @Bindable var client: EngineClient
  let workspaceId: String
  let taskId: String
  let close: () -> Void

  private var key: TaskKey { TaskKey(workspaceId: workspaceId, taskId: taskId) }
  private var detail: TaskShowResult? { client.taskDetails[key] }
  private var task: TaskRecord? {
    client.tasks.first { TaskKey($0) == key } ?? detail?.task
  }
  private var canSendComment: Bool {
    client.connected && !client.taskCommentsInFlight.contains(key)
      && client.taskCommentDrafts[key]?.contains { !$0.isWhitespace } == true
  }

  var body: some View {
    VStack(alignment: .leading, spacing: MacTheme.Space.x12) {
      detailHeader
      if let task {
        ScrollView { detailContent(task) }.scrollIndicators(.never)
        if let failure = client.openTaskRefusal {
          Text(failure).font(MacTheme.ui(MacTheme.TypeScale.control))
            .foregroundStyle(MacTheme.danger)
        }
        commentComposer
        dispatchAction(task)
      } else {
        Text("This task is no longer in the list.")
          .font(MacTheme.ui(MacTheme.TypeScale.caption))
          .foregroundStyle(MacTheme.secondary)
          .frame(maxWidth: .infinity, maxHeight: .infinity)
      }
    }
    .padding(EdgeInsets(top: 18, leading: 20, bottom: 18, trailing: 20))
    .macSheetSurface(.taskDetail).foregroundStyle(MacTheme.ink).closesOnEscape(close)
    .onAppear { client.showTaskDetail(key) }
    .onDisappear { if client.openTask == key { client.showTaskDetail(nil) } }
    .onChange(of: client.connected) { _, connected in
      if connected && detail == nil {
        client.refreshTask(workspaceId: workspaceId, taskId: taskId)
      }
    }
  }

  private var detailHeader: some View {
    HStack(spacing: MacTheme.Space.x8) {
      Text(taskId).font(MacTheme.mono(MacTheme.TypeScale.control, weight: .semibold))
        .foregroundStyle(MacTheme.muted)
      Spacer()
      TaskSheetCloseButton(action: close)
    }
  }

  private func detailContent(_ task: TaskRecord) -> some View {
    VStack(alignment: .leading, spacing: MacTheme.Space.x12) {
      Text(task.title).font(MacTheme.ui(MacTheme.TypeScale.heading, weight: .semibold))
        .lineSpacing(4).fixedSize(horizontal: false, vertical: true)
      taskFacts(task)
      runnerFacts(task)
      DetailSection(title: "Description", text: task.description)
      protectedBoundary(task.mustNotChange)
      if let verify = task.howToVerify { DetailSection(title: "How to verify", text: verify) }
      if let blocking = task.blocking {
        DetailGroup(title: "Blocking · \(blocking.kind.title)") {
          Text(blocking.reason).font(MacTheme.ui(MacTheme.TypeScale.control))
            .textSelection(.enabled)
          Button("Unblock") { client.unblockTask(task) }
            .buttonStyle(.floatingSecondary)
            .disabled(!client.connected || client.isTaskInFlight(task))
        }
      }
      if let detail {
        subitems(detail.subitems)
        attempts(detail.attempts)
      }
      summary(task)
      driftReview(task, comments: detail?.comments)
      if let detail {
        timeline(detail)
      } else {
        Text(TaskPresentation.detailPlaceholder(connected: client.connected))
          .font(MacTheme.ui(MacTheme.TypeScale.caption))
          .foregroundStyle(MacTheme.secondary)
      }
    }.frame(maxWidth: .infinity, alignment: .leading)
  }

  private func taskFacts(_ task: TaskRecord) -> some View {
    HStack(spacing: MacTheme.Space.x8) {
      stateMenu(task)
      TaskPriorityChip(priority: task.priority)
      if let name = client.ownerName(of: task) { TaskOwnerChip(name: name) }
      if let badge = task.reviewBadge { DetailPill(text: badge.title, color: badge.color) }
    }
  }

  private func stateMenu(_ task: TaskRecord) -> some View {
    let canMove = client.connected && !client.isTaskInFlight(task)
    return FloatingMenuPopover {
      DetailStatePill(state: task.state)
    } choices: { dismiss in
      TaskPresentation.moves(from: task.state).map { move in
        FloatingMenuChoice(
          move.title, destructive: move.to == .cancelled, enabled: canMove
        ) {
          client.moveTask(task, to: move.to, reason: ClientPolicy.taskMoveReason)
          dismiss()
        }
      }
    }
    .disabled(!canMove)
    .accessibilityLabel("State: \(task.state.title)")
  }

  private func runnerFacts(_ task: TaskRecord) -> some View {
    HStack(spacing: MacTheme.Space.x8) {
      Label(TaskPresentation.runnerName(task), systemImage: "cpu")
        .font(MacTheme.ui(MacTheme.TypeScale.small, weight: .semibold))
        .foregroundStyle(MacTheme.ink)
        .padding(.horizontal, MacTheme.Space.x10).padding(.vertical, MacTheme.Space.x4)
        .floatingHairline(in: Capsule())
      if let branch = task.worktree?.branch {
        Label("\(branch) · attempt \(task.currentAttempt)", systemImage: "arrow.triangle.branch")
          .font(MacTheme.mono(MacTheme.TypeScale.small, weight: .medium))
          .foregroundStyle(MacTheme.muted).lineLimit(1)
      }
    }
  }

  private func protectedBoundary(_ text: String) -> some View {
    DetailGroup(title: "Must not change") {
      Text(text).font(MacTheme.ui(MacTheme.TypeScale.control))
        .textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading)
        .floatingField(textArea: true)
    }
  }

  private func subitems(_ values: [Subitem]) -> some View {
    DetailGroup(title: TaskPresentation.subitemsTitle(values)) {
      if values.isEmpty {
        Text("No subitems.").font(MacTheme.ui(MacTheme.TypeScale.caption))
          .foregroundStyle(MacTheme.secondary)
      } else {
        ForEach(values, id: \.subitemId) { item in
          HStack(spacing: MacTheme.Space.x8) {
            Image(systemName: item.state == .done ? "checkmark.circle.fill" : "circle")
              .font(.system(size: MacTheme.TypeScale.label)).foregroundStyle(
                item.state == .done ? MacTheme.success : MacTheme.muted)
            Text(item.text).font(MacTheme.ui(MacTheme.TypeScale.caption, weight: .medium))
              .foregroundStyle(item.state == .done ? MacTheme.muted : MacTheme.ink)
            Spacer()
            if let agent = item.agent {
              Text(agent).font(MacTheme.ui(MacTheme.TypeScale.small))
                .foregroundStyle(MacTheme.muted)
            }
          }
        }
      }
    }
  }

  private func attempts(_ values: [Attempt]) -> some View {
    DetailGroup(title: "Attempts") {
      if values.isEmpty {
        Text("No attempts yet.").font(MacTheme.ui(MacTheme.TypeScale.caption))
          .foregroundStyle(MacTheme.secondary)
      }
      ForEach(values, id: \.n) { attempt in
        VStack(alignment: .leading, spacing: 3) {
          Text(TaskPresentation.attemptLine(attempt)).font(
            MacTheme.ui(MacTheme.TypeScale.control, weight: .semibold))
          Text(TaskPresentation.attemptOutcome(attempt)).font(
            MacTheme.ui(MacTheme.TypeScale.small)
          ).foregroundStyle(MacTheme.secondary)
          if let value = attempt.summary {
            Text(value).font(MacTheme.ui(MacTheme.TypeScale.small))
          }
        }
      }
    }
  }

  private func summary(_ task: TaskRecord) -> some View {
    DetailGroup(title: "Summary") {
      Text(task.summary ?? "No summary yet.")
        .font(MacTheme.ui(MacTheme.TypeScale.caption))
        .foregroundStyle(task.summary == nil ? MacTheme.secondary : MacTheme.ink)
    }
  }

  private func driftReview(_ task: TaskRecord, comments: [Comment]?) -> some View {
    DetailGroup(title: "Drift review") {
      DeclarationList(
        title: "Contract changes",
        values: task.contractChanges?.map(TaskPresentation.contractChange) ?? [])
      DeclarationList(
        title: "Out-of-scope edits",
        values: task.outOfScopeEdits?.map(TaskPresentation.outOfScopeEdit) ?? [])
      if let comments {
        let lines = TaskPresentation.driftFindings(comments)
        if lines.isEmpty {
          Text("No reviewer findings.").font(MacTheme.ui(MacTheme.TypeScale.caption))
            .foregroundStyle(MacTheme.secondary)
        } else {
          ForEach(Array(lines.enumerated()), id: \.offset) { _, line in
            FilePathText(line, workspaceId: workspaceId)
              .font(MacTheme.mono(MacTheme.TypeScale.small)).textSelection(.enabled)
          }
        }
      }
    }
  }

  private func timeline(_ detail: TaskShowResult) -> some View {
    DetailGroup(title: "History and comments") {
      ForEach(TaskPresentation.timeline(detail), id: \.id) { entry in
        HStack(alignment: .top, spacing: MacTheme.Space.x8) {
          Image(systemName: entry.author == nil ? "circle.fill" : "person.crop.circle.fill")
            .font(.system(size: MacTheme.TypeScale.micro)).foregroundStyle(MacTheme.muted)
            .padding(.top, MacTheme.Space.x3)
          VStack(alignment: .leading, spacing: MacTheme.Space.x2) {
            if let author = entry.author {
              Text(author).font(MacTheme.mono(MacTheme.TypeScale.micro, weight: .semibold))
                .padding(.horizontal, MacTheme.Space.x8).padding(.vertical, MacTheme.Space.x2)
                .background(taskOwnerColor(author), in: Capsule())
            }
            FilePathText(entry.text, workspaceId: workspaceId)
              .font(MacTheme.ui(MacTheme.TypeScale.control, weight: .medium))
              .foregroundStyle(entry.author == nil ? MacTheme.secondary : MacTheme.ink)
              .textSelection(.enabled)
            Text(entry.at).font(MacTheme.mono(MacTheme.TypeScale.micro, weight: .medium))
              .foregroundStyle(MacTheme.muted)
          }.frame(maxWidth: .infinity, alignment: .leading)
        }.padding(.vertical, MacTheme.Space.x3)
      }
    }
  }

  private var commentComposer: some View {
    HStack(spacing: MacTheme.Space.x8) {
      TextField("Comment…", text: draft)
        .font(MacTheme.ui(MacTheme.TypeScale.caption))
        .textFieldStyle(.plain)
        .disabled(!client.connected || client.taskCommentsInFlight.contains(key))
        .keepsHostPathsOut(of: draft, for: client)
        .onSubmit(sendComment)
      Button(action: sendComment) {
        Image(systemName: "arrow.up")
          .font(.system(size: MacTheme.TypeScale.label, weight: .semibold))
          .foregroundStyle(canSendComment ? MacTheme.ink : MacTheme.muted)
      }
      .buttonStyle(.plain)
      .disabled(!canSendComment)
      .accessibilityLabel("Send comment")
    }
    .floatingField()
  }

  @ViewBuilder
  private func dispatchAction(_ task: TaskRecord) -> some View {
    if !TaskPresentation.readyToDispatch([task]).isEmpty {
      HStack {
        Button {
          client.dispatchTask(task)
        } label: {
          Label("Dispatch to pane", systemImage: "paperplane")
        }
        .buttonStyle(.floatingPrimary)
        .disabled(!client.connected || client.isTaskInFlight(task))
        Spacer()
      }
    }
  }

  private var draft: Binding<String> {
    Binding {
      client.taskCommentDrafts[key] ?? ""
    } set: {
      client.taskCommentDrafts[key] = $0
    }
  }

  private func sendComment() {
    guard canSendComment else { return }
    client.sendTaskComment(key)
  }
}

struct DetailStatePill: View {
  let state: TaskState

  var body: some View {
    HStack(spacing: MacTheme.Space.x5) {
      Text(state.title).font(MacTheme.ui(MacTheme.TypeScale.small, weight: .semibold))
      Image(systemName: "chevron.down").font(
        .system(size: MacTheme.TypeScale.small, weight: .semibold))
    }
    .foregroundStyle(MacTheme.onAccent)
    .padding(.horizontal, MacTheme.Space.x10).padding(.vertical, MacTheme.Space.x4)
    .background(state.color, in: Capsule())
  }
}

struct DetailPill: View {
  let text: String
  let color: Color
  var body: some View {
    Text(text).font(MacTheme.ui(MacTheme.TypeScale.micro, weight: .semibold))
      .padding(.horizontal, MacTheme.Space.x9).padding(.vertical, MacTheme.Space.x5)
      .background(color.opacity(0.14), in: Capsule()).foregroundStyle(color)
  }
}

struct DetailSection: View {
  let title: String
  let text: String
  var body: some View {
    DetailGroup(title: title) {
      Text(text).font(MacTheme.ui(MacTheme.TypeScale.control)).textSelection(.enabled)
    }
  }
}

struct DetailGroup<Content: View>: View {
  let title: String
  @ViewBuilder let content: Content
  var body: some View {
    VStack(alignment: .leading, spacing: 9) {
      Text(title).font(MacTheme.ui(MacTheme.TypeScale.small, weight: .semibold))
        .foregroundStyle(MacTheme.secondary)
      content
    }.frame(maxWidth: .infinity, alignment: .leading)
  }
}

struct DeclarationList: View {
  let title: String
  let values: [String]
  var body: some View {
    VStack(alignment: .leading, spacing: 5) {
      Text(title).font(MacTheme.ui(MacTheme.TypeScale.small, weight: .semibold))
      if values.isEmpty {
        Text("None declared.").font(MacTheme.ui(MacTheme.TypeScale.small))
          .foregroundStyle(MacTheme.secondary)
      } else {
        ForEach(values, id: \.self) { Text($0).font(MacTheme.mono(MacTheme.TypeScale.small)) }
      }
    }.frame(maxWidth: .infinity, alignment: .leading).floatingField(textArea: true)
  }
}
