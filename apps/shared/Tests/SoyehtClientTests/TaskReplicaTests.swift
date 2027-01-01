import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

private func task(
  workspace: String = "workspace", id: String = "WS-1", phrase: String = "available to claim",
  state: TaskState = .todo, ownerPaneId: String? = nil, raceId: String? = nil
) -> TaskRecord {
  TaskRecord(
    workspaceId: workspace, taskId: id, title: "Keep the board current",
    description: "Apply task events", mustNotChange: "The engine owns state", state: state,
    priority: .high, ownerPaneId: ownerPaneId, dependencies: [], currentAttempt: 0,
    prContract: false, createdAt: "2026-09-12T00:00:00Z", createdBy: "you", version: 1,
    phrase: phrase, raceId: raceId)
}

private func pane() -> Pane {
  Pane(
    paneId: "pane-1", workspaceId: "workspace", name: "Agent", cwd: "/tmp",
    mode: .agent, state: .idle, source: .protocol, confidence: 1, phrase: "Ready",
    generation: 1, cols: 80, rows: 24, record: true)
}

@MainActor private func holdFirstTaskShow(
  on client: EngineClient, then second: TaskShowResult, onShow: @escaping @MainActor () -> Void
) async throws -> CheckedContinuation<JsonValue, Error> {
  var held: CheckedContinuation<JsonValue, Error>?
  var first = true
  client.requestStub = { method, _ in
    guard method == .taskShow else { throw ClientFailure.invalidFrame }
    onShow()
    if first {
      first = false
      return try await withCheckedThrowingContinuation { held = $0 }
    }
    return try .encoded(second)
  }
  client.refreshTask(workspaceId: second.task.workspaceId, taskId: second.task.taskId)
  try await waitUntil { held != nil }
  return try #require(held)
}

@MainActor @Test func staleTaskShowDoesNotOverwriteNewerCommentOrSubitemAndRefreshes()
  async throws
{
  let client = EngineClient(socket: "/tmp/sn-task-stale-detail/engine.sock")
  client.connected = true
  let record = task(workspace: "ws-a", id: "WS-1")
  let key = TaskKey(record)
  let openItem = Subitem(subitemId: "WS-1-T01", taskId: "WS-1", text: "Step", state: .open)
  let doneItem = Subitem(subitemId: "WS-1-T01", taskId: "WS-1", text: "Step", state: .done)
  let comment = Comment(
    commentId: "c-1", taskId: "WS-1", author: "you", text: "Fresh", at: "2026-09-12T00:00:05Z")
  let stale = TaskShowResult(
    task: record, subitems: [openItem], comments: [], attempts: [], history: [])
  let fresh = TaskShowResult(
    task: record, subitems: [doneItem], comments: [comment], attempts: [], history: [])
  client.upsertTask(record)
  client.taskDetails[key] = stale

  var shows = 0
  let held = try await holdFirstTaskShow(on: client, then: fresh) { shows += 1 }
  try client.applyTaskEvent(
    .taskCommented,
    .encoded(
      TaskCommentedEvent(
        eventId: "1", at: comment.at, workspaceId: "ws-a", taskId: "WS-1", comment: comment)))
  try client.applyTaskEvent(
    .taskSubitemChanged,
    .encoded(
      TaskSubitemChangedEvent(
        eventId: "2", at: comment.at, workspaceId: "ws-a", taskId: "WS-1", subitem: doneItem)))

  held.resume(returning: try .encoded(stale))
  try await waitUntil { shows == 2 && client.taskDetails[key]?.comments.count == 1 }
  #expect(client.taskDetails[key]?.comments.map(\.commentId) == ["c-1"])
  #expect(client.taskDetails[key]?.subitems.first?.state == .done)
}

@MainActor @Test func staleTaskShowAtOlderVersionReloadsInsteadOfStayingEmpty() async throws {
  let client = EngineClient(socket: "/tmp/sn-task-stale-version/engine.sock")
  client.connected = true
  let first = task(workspace: "ws-a", id: "WS-1", state: .todo)
  var newer = task(workspace: "ws-a", id: "WS-1", state: .in_progress, ownerPaneId: "p-1")
  newer.version = 2
  let key = TaskKey(first)
  client.upsertTask(first)

  var shows = 0
  let fresh = TaskShowResult(task: newer, subitems: [], comments: [], attempts: [], history: [])
  let held = try await holdFirstTaskShow(on: client, then: fresh) { shows += 1 }
  client.upsertTask(newer)

  held.resume(
    returning: try .encoded(
      TaskShowResult(task: first, subitems: [], comments: [], attempts: [], history: [])))
  try await waitUntil { client.taskDetails[key] != nil }

  #expect(shows == 2)
  #expect(client.taskDetails[key]?.task.version == 2)
  #expect(client.taskDetails[key]?.task.state == .in_progress)
}

@MainActor @Test func taskSnapshotReplacesBoardAttentionAndLoopFacts() throws {
  let client = EngineClient(socket: "/tmp/sn-task-replica/engine.sock")
  let attention = AttentionItem(
    attentionId: "attention-1", paneId: "pane-1", message: "Needs an answer",
    createdAt: "2026-09-12T00:01:00Z")
  let loop = LoopConfig(
    prompt: "Take the next task", interval: 30, maxRounds: 10, stopWhen: .three_empty,
    enabled: true, rounds: 2, emptyResults: 1)
  try client.applyTaskSnapshot(
    [
      "tasks": [.encoded(task())],
      "attention": [.encoded(attention)],
      "loops": [
        .object(["paneId": .string("pane-1"), "config": try .encoded(loop)])
      ],
    ], panes: [pane()])

  #expect(client.tasks(in: "workspace").map(\.taskId) == ["WS-1"])
  #expect(client.attention(in: "workspace").map(\.attentionId) == ["attention-1"])
  #expect(client.paneLoops["pane-1"]?.rounds == 2)

  try client.applyTaskSnapshot(["tasks": [], "attention": [], "loops": []], panes: [pane()])
  #expect(client.tasks.isEmpty)
  #expect(client.attention(in: "workspace").isEmpty)
  #expect(client.paneLoops.isEmpty)
}

@MainActor @Test func taskEventsUpdateOnlyEnginePublishedFacts() throws {
  let client = EngineClient(socket: "/tmp/sn-task-events/engine.sock")
  let created = task()
  try client.applyTaskEvent(
    .taskCreated,
    .encoded(
      TaskCreatedEvent(
        eventId: "1", at: "2026-09-12T00:00:00Z", task: created)))
  try client.applyTaskEvent(
    .taskPhraseChanged,
    .encoded(
      TaskPhraseChangedEvent(
        eventId: "2", at: "2026-09-12T00:00:01Z", workspaceId: "workspace",
        taskId: "WS-1", phrase: "waiting for your permission")))

  #expect(client.tasks.count == 1)
  #expect(client.tasks.first?.phrase == "waiting for your permission")

  let key = TaskKey(created)
  client.taskDetails[key] = TaskShowResult(
    task: created, subitems: [], comments: [], attempts: [], history: [])
  let comment = Comment(
    commentId: "comment-1", taskId: "WS-1", author: "system", text: "Review returned",
    at: "2026-09-12T00:00:02Z")
  try client.applyTaskEvent(
    .taskCommented,
    .encoded(
      TaskCommentedEvent(
        eventId: "3", at: comment.at, workspaceId: "workspace", taskId: "WS-1",
        comment: comment)))
  #expect(client.taskDetails[key]?.comments.map(\.commentId) == ["comment-1"])
}

@MainActor @Test func twoWorkspacesWithSameTaskNumberStayIsolated() throws {
  let client = EngineClient(socket: "/tmp/sn-task-workspaces/engine.sock")
  let taskA = task(workspace: "ws-a", id: "WS-1", phrase: "in A")
  let taskB = task(workspace: "ws-b", id: "WS-1", phrase: "in B")
  let keyA = TaskKey(taskA)
  let keyB = TaskKey(taskB)
  try client.applyTaskEvent(
    .taskCreated,
    .encoded(TaskCreatedEvent(eventId: "1", at: "2026-09-12T00:00:00Z", task: taskA)))
  try client.applyTaskEvent(
    .taskCreated,
    .encoded(TaskCreatedEvent(eventId: "2", at: "2026-09-12T00:00:01Z", task: taskB)))
  #expect(client.tasks(in: "ws-a").map(\.phrase) == ["in A"])
  #expect(client.tasks(in: "ws-b").map(\.phrase) == ["in B"])

  client.taskDetails[keyA] = TaskShowResult(
    task: taskA, subitems: [], comments: [], attempts: [], history: [])
  client.taskDetails[keyB] = TaskShowResult(
    task: taskB, subitems: [], comments: [], attempts: [], history: [])
  try client.applyTaskEvent(
    .taskPhraseChanged,
    .encoded(
      TaskPhraseChangedEvent(
        eventId: "3", at: "2026-09-12T00:00:02Z", workspaceId: "ws-b", taskId: "WS-1",
        phrase: "edited in B")))
  let commentB = Comment(
    commentId: "c-b", taskId: "WS-1", author: "you", text: "Note in B",
    at: "2026-09-12T00:00:03Z")
  try client.applyTaskEvent(
    .taskCommented,
    .encoded(
      TaskCommentedEvent(
        eventId: "4", at: commentB.at, workspaceId: "ws-b", taskId: "WS-1", comment: commentB)))
  let subitemB = Subitem(subitemId: "WS-1-T01", taskId: "WS-1", text: "Step B", state: .open)
  try client.applyTaskEvent(
    .taskSubitemChanged,
    .encoded(
      TaskSubitemChangedEvent(
        eventId: "5", at: "2026-09-12T00:00:04Z", workspaceId: "ws-b", taskId: "WS-1",
        subitem: subitemB)))

  #expect(client.tasks(in: "ws-a").first?.phrase == "in A")
  #expect(client.tasks(in: "ws-b").first?.phrase == "edited in B")
  #expect(client.taskDetails[keyA]?.comments.isEmpty == true)
  #expect(client.taskDetails[keyA]?.subitems.isEmpty == true)
  #expect(client.taskDetails[keyB]?.comments.map(\.commentId) == ["c-b"])
  #expect(client.taskDetails[keyB]?.subitems.map(\.subitemId) == ["WS-1-T01"])
  #expect(keyA.text != keyB.text)
}

@MainActor @Test func aClosedWorkspaceTakesItsTasksAndNoticesAndNoLateAnswerBringsThemBack()
  async throws
{
  let client = EngineClient(socket: "/tmp/sn-task-closed/engine.sock")
  let (closed, open) = (task(workspace: "ws-a"), task(workspace: "ws-b"))
  let item = AttentionItem(
    attentionId: "a-1", paneId: "p", message: "Asks", createdAt: "2026-09-12T00:00:00Z")
  let asks = try JsonValue.encoded(
    AttentionChangedEvent(
      eventId: "1", at: item.createdAt, workspaceId: "ws-a", count: 1, items: [item]))
  client.requestStub = { method, _ in
    guard method == .taskList else { throw ClientFailure.invalidFrame }
    return try .encoded(TaskListResult(items: [closed], nextCursor: nil))
  }
  client.upsertTask(open)
  for late in [false, true] {
    client.upsertTask(closed)
    try client.applyAttentionEvent(asks)
    try await client.loadTasks("ws-a")
    #expect(client.tasks(in: "ws-a").isEmpty == late)
    #expect(client.attention(in: "ws-a").isEmpty == late)
    client.forgetWorkspace("ws-a")
  }
  #expect(client.tasks(in: "ws-a").isEmpty && client.attention(in: "ws-a").isEmpty)
  #expect(client.tasks(in: "ws-b").count == 1)
}

@MainActor @Test func taskSnapshotClearsStaleDetailsAndReloadsOpenTask() async throws {
  let client = EngineClient(socket: "/tmp/sn-task-prune/engine.sock")
  let open = task(workspace: "ws-a", id: "WS-1", state: .todo)
  let closed = task(workspace: "ws-a", id: "WS-2", state: .todo)
  let gone = task(workspace: "ws-a", id: "WS-3", state: .todo)
  let oldComment = Comment(
    commentId: "c-old", taskId: "WS-1", author: "you", text: "Before drop",
    at: "2026-09-12T00:00:01Z")
  let newComment = Comment(
    commentId: "c-new", taskId: "WS-1", author: "system", text: "After drop",
    at: "2026-09-12T00:00:02Z")
  client.taskDetails[TaskKey(open)] = TaskShowResult(
    task: open, subitems: [], comments: [oldComment], attempts: [], history: [])
  client.taskDetails[TaskKey(closed)] = TaskShowResult(
    task: closed, subitems: [], comments: [], attempts: [], history: [])
  client.taskDetails[TaskKey(gone)] = TaskShowResult(
    task: gone, subitems: [], comments: [], attempts: [], history: [])
  client.showTaskDetail(TaskKey(open))

  let updated = task(workspace: "ws-a", id: "WS-1", phrase: "reviewed", state: .in_review)
  var reloadedIds: [String] = []
  client.requestStub = { method, params in
    guard method == .taskShow else { throw ClientFailure.invalidFrame }
    let req = try params.decoded(TaskShowParams.self)
    reloadedIds.append(req.taskId)
    return try .encoded(
      TaskShowResult(
        task: updated, subitems: [], comments: [newComment], attempts: [], history: []))
  }

  try client.applyTaskSnapshot(["tasks": [.encoded(updated), .encoded(closed)]], panes: [])
  #expect(client.taskDetails[TaskKey(open)] == nil)
  #expect(client.taskDetails[TaskKey(closed)] == nil)
  #expect(client.taskDetails[TaskKey(gone)] == nil)

  try await waitUntil { client.taskDetails[TaskKey(open)] != nil }
  #expect(reloadedIds == ["WS-1"])
  #expect(client.taskDetails[TaskKey(open)]?.task.state == .in_review)
  #expect(client.taskDetails[TaskKey(open)]?.comments.map(\.commentId) == ["c-new"])

  reloadedIds.removeAll()
  try client.applyTaskSnapshot(["tasks": []], panes: [])
  for _ in 0..<50 { await Task.yield() }
  #expect(client.taskDetails[TaskKey(open)] == nil)
  #expect(reloadedIds.isEmpty)
}

@MainActor @Test func olderTaskVersionDoesNotOverwriteNewerTaskOrDetail() {
  let client = EngineClient(socket: "/tmp/sn-task-version/engine.sock")
  var newer = task(workspace: "ws-a", id: "WS-1", phrase: "cancelled", state: .cancelled)
  newer.version = 3
  let key = TaskKey(newer)
  client.upsertTask(newer)
  client.taskDetails[key] = TaskShowResult(
    task: newer, subitems: [], comments: [], attempts: [], history: [])

  var stale = task(
    workspace: "ws-a", id: "WS-1", phrase: "working", state: .in_progress, ownerPaneId: "p-1")
  stale.version = 1
  client.upsertTask(stale)
  #expect(client.tasks(in: "ws-a").first?.state == .cancelled)
  #expect(client.tasks(in: "ws-a").first?.version == 3)
  #expect(client.taskDetails[key]?.task.state == .cancelled)
  #expect(client.taskDetails[key]?.task.version == 3)

  var same = newer
  same.phrase = "still cancelled"
  client.upsertTask(same)
  #expect(client.tasks(in: "ws-a").first?.phrase == "still cancelled")
  #expect(client.taskDetails[key]?.task.phrase == "still cancelled")

  var next = task(workspace: "ws-a", id: "WS-1", phrase: "reopened", state: .todo)
  next.version = 4
  client.upsertTask(next)
  #expect(client.tasks(in: "ws-a").first?.state == .todo)
  #expect(client.tasks(in: "ws-a").first?.version == 4)
  #expect(client.taskDetails[key]?.task.state == .todo)
}

@MainActor @Test func attentionAndLoopEventsReplaceTheirPublishedState() throws {
  let client = EngineClient(socket: "/tmp/sn-task-attention/engine.sock")
  let item = AttentionItem(
    attentionId: "attention-2", paneId: "pane-1", message: "Check failed",
    createdAt: "2026-09-12T00:00:00Z")
  try client.applyAttentionEvent(
    .encoded(
      AttentionChangedEvent(
        eventId: "4", at: "2026-09-12T00:00:03Z", workspaceId: "workspace", count: 1,
        items: [item])))
  #expect(client.attention(in: "workspace").first?.message == "Check failed")

  client.paneLoops["pane-1"] = LoopConfig(
    prompt: "Take the next task", interval: 30, maxRounds: 10, stopWhen: .three_empty,
    enabled: true)
  try client.applyLoopEvent(
    .loopTick,
    .encoded(
      LoopTickEvent(
        eventId: "5", at: "2026-09-12T00:00:04Z", paneId: "pane-1", round: 3,
        of: 10)))
  #expect(client.paneLoops["pane-1"]?.rounds == 3)
  try client.applyLoopEvent(
    .loopStopped,
    .encoded(
      LoopStoppedEvent(
        eventId: "6", at: "2026-09-12T00:00:05Z", paneId: "pane-1",
        reason: "three empty results")))
  #expect(client.paneLoops["pane-1"]?.enabled == false)
}

@MainActor @Test func aTaskTakesOneChangeAtATimeAndARefusalIsToldWhereThePersonIs() async throws {
  let client = EngineClient(socket: "/tmp/sn-task-refused/engine.sock")
  let record = task()
  let key = TaskKey(record)
  client.showTaskDetail(key)
  client.change(key, \.tasksInFlight) { throw ClientFailure.disconnected }
  #expect(client.isTaskInFlight(record))
  // The first one is on its way: this one is not sent.
  client.change(key, \.tasksInFlight) { Issue.record("a second change was sent") }
  while client.isTaskInFlight(record) { await Task.yield() }
  #expect(client.openTaskRefusal != nil && client.problem == nil)

  // Closing the detail clears the refusal so the next task opened does not inherit it.
  client.showTaskDetail(nil)
  #expect(client.openTask == nil && client.openTaskRefusal == nil)

  // Switching directly to another task also clears a prior refusal.
  client.showTaskDetail(key)
  client.change(key, \.tasksInFlight) { throw ClientFailure.disconnected }
  while client.isTaskInFlight(record) { await Task.yield() }
  #expect(client.openTaskRefusal != nil)
  let other = TaskKey(workspaceId: "workspace", taskId: "WS-2")
  client.showTaskDetail(other)
  #expect(client.openTask == other && client.openTaskRefusal == nil)

  // The detail was closed before the answer: the window says it, and not the next detail.
  client.showTaskDetail(key)
  client.change(key, \.taskCommentsInFlight) { throw ClientFailure.disconnected }
  client.showTaskDetail(nil)
  while !client.taskCommentsInFlight.isEmpty { await Task.yield() }
  #expect(client.openTaskRefusal == nil && client.problem != nil)

  client.taskCommentDrafts[key] = " \n"
  client.sendTaskComment(key)
  #expect(client.taskCommentsInFlight.isEmpty)
}

@MainActor @Test func unblockTaskSendsTaskUnblockAndRefreshesTaskAndDetail() async throws {
  let client = EngineClient(socket: "/tmp/sn-task-unblock/engine.sock")
  client.connected = true
  var blocked = task(id: "WS-8")
  blocked.blocking = Blocking(kind: .missing_information, reason: "needs a token")
  let unblocked = task(id: "WS-8")
  let key = TaskKey(blocked)
  client.upsertTask(blocked)
  client.openTask = key

  var seen: [RequestMethod] = []
  client.requestStub = { method, params in
    seen.append(method)
    switch method {
    case .taskUnblock:
      let request = try params.decoded(TaskUnblockParams.self)
      #expect(request.workspaceId == blocked.workspaceId)
      #expect(request.taskId == blocked.taskId)
      #expect(request.reason == nil)
      #expect(!request.idempotencyKey.isEmpty)
      return try .encoded(TaskUnblockResult(task: unblocked))
    case .taskShow:
      return try .encoded(
        TaskShowResult(task: unblocked, subitems: [], comments: [], attempts: [], history: []))
    default:
      throw ClientFailure.invalidFrame
    }
  }

  client.unblockTask(blocked)
  #expect(client.isTaskInFlight(blocked))
  while client.isTaskInFlight(blocked) { await Task.yield() }
  try await waitUntil { client.taskDetails[key] != nil }

  #expect(seen == [.taskUnblock, .taskShow])
  #expect(client.tasks(in: blocked.workspaceId).first?.blocking == nil)
  #expect(client.taskDetails[key]?.task.blocking == nil)
  #expect(client.openTaskRefusal == nil)

  client.requestStub = { _, _ in throw ClientFailure.disconnected }
  client.unblockTask(blocked)
  while client.isTaskInFlight(blocked) { await Task.yield() }
  #expect(client.openTaskRefusal != nil)
}

@MainActor @Test func keepingARacePaneHidesTheOtherPlanWhileWaitingAndRestoresItOnRefusal()
  async throws
{
  let client = EngineClient(socket: "/tmp/sn-race-keep/engine.sock")
  client.upsertTask(
    task(id: "WS-1", state: .in_progress, ownerPaneId: "p1", raceId: "r1"))
  client.upsertTask(
    task(id: "WS-2", state: .in_progress, ownerPaneId: "p2", raceId: "r1"))
  let plan1 = try #require(client.raceKeepPlan(for: "p1"))
  let plan2 = try #require(client.raceKeepPlan(for: "p2"))

  var held: CheckedContinuation<JsonValue, Error>?
  var methods: [RequestMethod] = []
  client.requestStub = { method, _ in
    methods.append(method)
    return try await withCheckedThrowingContinuation { held = $0 }
  }
  let keeping = Task { await client.keepRacePane(plan1) }
  while held == nil { await Task.yield() }

  #expect(client.raceKeepPlan(for: "p2") == nil)
  #expect(client.raceKeepPlan(for: "p1") == nil)

  await client.keepRacePane(plan2)
  #expect(methods == [.taskMove])

  held?.resume(throwing: ClientFailure.invalidFrame)
  await keeping.value

  #expect(client.raceKeepPlan(for: "p2") == plan2)
  #expect(client.raceKeepPlan(for: "p1") == plan1)
  #expect(methods == [.taskMove])
}

@MainActor @Test func movingOrUnblockingTaskDoesNotFailWhenFollowUpShowFails() async throws {
  let client = EngineClient(socket: "/tmp/sn-task-refresh-fail/engine.sock")
  client.connected = true
  var blocked = task(id: "WS-9", state: .todo)
  blocked.blocking = Blocking(kind: .missing_information, reason: "needs input")
  let moved = task(id: "WS-9", state: .in_progress)
  let unblocked = task(id: "WS-9", state: .in_progress)
  client.upsertTask(blocked)
  client.showTaskDetail(TaskKey(blocked))
  var showAttempts = 0
  client.requestStub = { method, _ in
    switch method {
    case .taskMove: return try .encoded(TaskMoveResult(task: moved))
    case .taskUnblock: return try .encoded(TaskUnblockResult(task: unblocked))
    case .taskShow:
      showAttempts += 1
      throw ClientFailure.requestTimeout(method.rawValue)
    default: throw ClientFailure.invalidFrame
    }
  }
  client.moveTask(blocked, to: .in_progress, reason: "start")
  while client.isTaskInFlight(blocked) { await Task.yield() }
  #expect(client.tasks(in: blocked.workspaceId).first?.state == .in_progress)
  #expect(client.openTaskRefusal == nil && client.problem == nil)

  client.unblockTask(blocked)
  while client.isTaskInFlight(blocked) { await Task.yield() }
  try await waitUntil { showAttempts >= 2 && client.quietFailures >= 2 }
  #expect(client.tasks(in: blocked.workspaceId).first?.blocking == nil)
  #expect(client.openTaskRefusal == nil && client.problem == nil)
}
