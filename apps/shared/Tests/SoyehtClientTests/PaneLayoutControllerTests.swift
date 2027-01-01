import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

@Test func layoutFailureUsesAFixedUserMessageInsteadOfTheTransportError() {
  let failure = PaneLayoutCommitFailure(workspaceId: "workspace", message: "unauthorized: 401")

  #expect(
    PaneLayoutCommitFailure.userMessage
      == "Couldn't save the layout. The last saved arrangement is back.")
  #expect(!PaneLayoutCommitFailure.userMessage.contains(failure.message))
}

@Test @MainActor
func gestureDraftIsLocalUntilCommitAndThenBecomesCustom() async throws {
  let probe = PaneLayoutPersistProbe()
  let controller = PaneLayoutController(persist: probe.persist)
  let initial = horizontalTree("a", "b")
  let moved = verticalTree("b", "a")
  controller.synchronize(
    workspaceId: "workspace", confirmed: PaneLayoutState(tree: initial, mode: .automatic))

  #expect(try controller.beginDraft(workspaceId: "workspace") == initial)
  try controller.updateDraft(workspaceId: "workspace", tree: moved)
  #expect(controller.presentation(for: "workspace")?.displayed.tree == moved)
  #expect(controller.presentation(for: "workspace")?.confirmed.tree == initial)
  #expect(probe.requests.isEmpty)

  controller.cancelDraft(workspaceId: "workspace")
  #expect(controller.presentation(for: "workspace")?.displayed.tree == initial)

  _ = try controller.beginDraft(workspaceId: "workspace")
  try controller.updateDraft(workspaceId: "workspace", tree: moved)
  try controller.commitDraft(workspaceId: "workspace")
  await expectEventually { probe.requests.count == 1 }

  #expect(probe.requests[0].state.tree == moved)
  #expect(probe.requests[0].state.mode == .custom)
  #expect(controller.presentation(for: "workspace")?.displayed.tree == moved)
  #expect(controller.presentation(for: "workspace")?.confirmed.tree == initial)

  probe.succeedNext()
  await expectEventually { controller.presentation(for: "workspace")?.isPersisting == false }
  #expect(controller.presentation(for: "workspace")?.confirmed == probe.requests[0].state)
}

@Test @MainActor
func commitsAreSerializedAndAnOlderReplyNeverBeatsANewerDraft() async throws {
  let probe = PaneLayoutPersistProbe()
  let controller = PaneLayoutController(persist: probe.persist)
  let initial = horizontalTree("a", "b")
  let first = verticalTree("a", "b")
  let second = verticalTree("b", "a")
  let newestDraft = weightedHorizontalTree("b", "a")
  controller.synchronize(
    workspaceId: "workspace", confirmed: PaneLayoutState(tree: initial, mode: .automatic))

  try controller.commit(tree: first, workspaceId: "workspace")
  await expectEventually { probe.requests.count == 1 }
  try controller.commit(tree: second, workspaceId: "workspace")
  await Task.yield()

  #expect(probe.requests.count == 1)
  #expect(controller.presentation(for: "workspace")?.pendingCommitCount == 2)
  #expect(controller.presentation(for: "workspace")?.displayed.tree == second)

  probe.succeedNext()
  await expectEventually { probe.requests.count == 2 }
  #expect(controller.presentation(for: "workspace")?.confirmed.tree == first)
  #expect(controller.presentation(for: "workspace")?.displayed.tree == second)

  _ = try controller.beginDraft(workspaceId: "workspace")
  try controller.updateDraft(workspaceId: "workspace", tree: newestDraft)
  probe.succeedNext()
  await expectEventually { controller.presentation(for: "workspace")?.isPersisting == false }

  let withDraft = try #require(controller.presentation(for: "workspace"))
  #expect(withDraft.confirmed.tree == second)
  #expect(withDraft.displayed.tree == newestDraft)
  #expect(withDraft.draftTree == newestDraft)

  controller.cancelDraft(workspaceId: "workspace")
  #expect(controller.presentation(for: "workspace")?.displayed.tree == second)
}

@Test @MainActor
func aFailedCommitDropsDependentStatesAndRestoresTheLatestConfirmation() async throws {
  let probe = PaneLayoutPersistProbe()
  let controller = PaneLayoutController(persist: probe.persist)
  let initial = horizontalTree("a", "b")
  let confirmed = verticalTree("a", "b")
  let failing = verticalTree("b", "a")
  let dependent = weightedHorizontalTree("a", "b")
  controller.synchronize(
    workspaceId: "workspace", confirmed: PaneLayoutState(tree: initial, mode: .automatic))

  try controller.commit(tree: confirmed, workspaceId: "workspace")
  await expectEventually { probe.requests.count == 1 }
  probe.succeedNext()
  await expectEventually { controller.presentation(for: "workspace")?.isPersisting == false }

  try controller.commit(tree: failing, workspaceId: "workspace")
  await expectEventually { probe.requests.count == 2 }
  try controller.commit(tree: dependent, workspaceId: "workspace")
  probe.failNext(PaneLayoutProbeError.refused)
  await expectEventually { controller.presentation(for: "workspace")?.isPersisting == false }

  let restored = try #require(controller.presentation(for: "workspace"))
  #expect(restored.confirmed.tree == confirmed)
  #expect(restored.displayed.tree == confirmed)
  #expect(restored.pendingCommitCount == 0)
  #expect(
    controller.failure
      == PaneLayoutCommitFailure(
        workspaceId: "workspace", message: "layout refused"))
  #expect(probe.requests.count == 2)
}

@Test @MainActor
func aPaneCreatedBeforeLayoutFailureRemainsVisibleThroughReconciliation() async throws {
  let probe = PaneLayoutPersistProbe()
  let controller = PaneLayoutController(persist: probe.persist)
  let initial = PaneLayoutTree.leaf(PaneLayoutLeaf(paneId: "anchor", kind: .terminal))
  let split = try PaneLayoutTreeMutation.splitting(
    initial, anchorPaneId: "anchor",
    newLeaf: PaneLayoutLeaf(paneId: "created", kind: .terminal), axis: .horizontal)
  controller.synchronize(
    workspaceId: "workspace", confirmed: PaneLayoutState(tree: initial, mode: .custom))

  try controller.commit(tree: split, workspaceId: "workspace")
  await expectEventually { probe.requests.count == 1 }
  probe.failNext(PaneLayoutProbeError.refused)
  await expectEventually { controller.presentation(for: "workspace")?.isPersisting == false }
  #expect(controller.presentation(for: "workspace")?.displayed.tree == initial)

  let reconciled = try controller.reconciledPresentation(
    for: "workspace", livePanes: [terminalPane("anchor"), terminalPane("created")],
    sizing: testSizing)
  #expect(reconciled.insertedPaneIds == ["created"])
  #expect(reconciled.state.mode == .custom)
  #expect(Set(reconciled.state.tree?.paneIdsInCanonicalOrder ?? []) == ["anchor", "created"])
}

@Test @MainActor
func firstSplitUsesTheReconciledLiveTreeWhenNoLayoutWasStoredYet() async throws {
  let (probe, controller) = unstoredAutomaticWorkspace()

  let reconciled = try controller.reconciledPresentation(
    for: "workspace", livePanes: [terminalPane("anchor"), terminalPane("created")],
    sizing: testSizing)
  let displayed = try #require(reconciled.state.tree)
  let base = try #require(displayed.removingPane(withId: "created"))
  let split = try PaneLayoutTreeMutation.splitting(
    base, anchorPaneId: "anchor",
    newLeaf: PaneLayoutLeaf(paneId: "created", kind: .terminal), axis: .horizontal)

  try controller.commit(tree: split, workspaceId: "workspace")
  await expectEventually { probe.requests.count == 1 }
  #expect(probe.requests[0].state.tree == split)
  #expect(probe.requests[0].state.mode == .custom)
}

@Test @MainActor
func firstPaneMoveInAnAutomaticWorkspaceDraftsFromTheReconciledTree() async throws {
  let (probe, controller) = unstoredAutomaticWorkspace()

  #expect(throws: PaneLayoutControllerError.missingTree("workspace")) {
    try controller.beginDraft(workspaceId: "workspace")
  }
  let base = try controller.beginDraft(
    workspaceId: "workspace", livePanes: [terminalPane("anchor"), terminalPane("created")],
    sizing: testSizing)
  #expect(Set(base.paneIdsInCanonicalOrder) == ["anchor", "created"])
  #expect(controller.presentation(for: "workspace")?.draftTree == base)
  #expect(controller.presentation(for: "workspace")?.confirmed.tree == nil)

  let moved = try PaneLayoutTreeMutation.moving(
    base, paneId: "created", relativeTo: "anchor", zone: .left)
  try controller.updateDraft(workspaceId: "workspace", tree: moved)
  try controller.commitDraft(workspaceId: "workspace")
  await expectEventually { probe.requests.first?.state.tree == moved }
  #expect(probe.requests.first?.state.mode == .custom)
}

@Test @MainActor
func draftWithLivePanesKeepsTheStoredTreeAndRejectsAnUnknownWorkspace() throws {
  let controller = PaneLayoutController(persist: PaneLayoutPersistProbe().persist)
  let stored = horizontalTree("a", "b")
  controller.synchronize(
    workspaceId: "workspace", confirmed: PaneLayoutState(tree: stored, mode: .custom))

  #expect(
    try controller.beginDraft(
      workspaceId: "workspace", livePanes: [terminalPane("a"), terminalPane("b")],
      sizing: testSizing) == stored)
  #expect(
    try controller.beginDraft(
      workspaceId: "workspace", livePanes: [terminalPane("a")], sizing: testSizing)
      == .leaf(PaneLayoutLeaf(paneId: "a", kind: .terminal)))
  #expect(throws: PaneLayoutControllerError.missingWorkspace("other")) {
    try controller.beginDraft(workspaceId: "other", livePanes: [Pane](), sizing: testSizing)
  }
}

@Test @MainActor
func draftWithLivePanesIncludesAPaneAddedSinceTheStoredTree() throws {
  let stored = PaneLayoutState(tree: horizontalTree("a", "b"), mode: .custom)
  let controller = PaneLayoutController(persist: PaneLayoutPersistProbe().persist)
  controller.synchronize(workspaceId: "workspace", confirmed: stored)
  let draft = try controller.beginDraft(
    workspaceId: "workspace",
    livePanes: [terminalPane("a"), terminalPane("b"), terminalPane("c")],
    sizing: testSizing)

  #expect(Set(draft.paneIdsInCanonicalOrder) == ["a", "b", "c"])
  #expect(controller.presentation(for: "workspace")?.confirmed == stored)
}

@Test @MainActor
func anAuthoritativeUpdateChangesConfirmationButNotQueuedPresentation() async throws {
  let probe = PaneLayoutPersistProbe()
  let controller = PaneLayoutController(persist: probe.persist)
  let initial = horizontalTree("a", "b")
  let queued = verticalTree("b", "a")
  let serverEvent = verticalTree("a", "b")
  controller.synchronize(
    workspaceId: "workspace", confirmed: PaneLayoutState(tree: initial, mode: .automatic))

  try controller.commit(tree: queued, workspaceId: "workspace")
  await expectEventually { probe.requests.count == 1 }
  controller.synchronize(
    workspaceId: "workspace", confirmed: PaneLayoutState(tree: serverEvent, mode: .custom))

  let duringRequest = try #require(controller.presentation(for: "workspace"))
  #expect(duringRequest.confirmed.tree == serverEvent)
  #expect(duringRequest.displayed.tree == queued)

  probe.succeedNext()
  await expectEventually { controller.presentation(for: "workspace")?.isPersisting == false }
  #expect(controller.presentation(for: "workspace")?.confirmed.tree == serverEvent)
  #expect(controller.presentation(for: "workspace")?.displayed.tree == serverEvent)
}

@Test @MainActor
func synchronizingAClosedPanePrunesActiveDraftsAndQueuedCommits() async throws {
  let probe = PaneLayoutPersistProbe()
  let controller = PaneLayoutController(persist: probe.persist)
  let three = try PaneLayoutTreeMutation.splitting(
    horizontalTree("a", "b"), anchorPaneId: "b",
    newLeaf: PaneLayoutLeaf(paneId: "c", kind: .terminal), axis: .vertical)
  let edited = try PaneLayoutTreeMutation.splitting(
    verticalTree("b", "a"), anchorPaneId: "a",
    newLeaf: PaneLayoutLeaf(paneId: "c", kind: .terminal), axis: .horizontal)
  let two = horizontalTree("a", "b")
  let pruned = verticalTree("b", "a")
  controller.synchronize(
    workspaceId: "workspace", confirmed: PaneLayoutState(tree: three, mode: .custom))

  _ = try controller.beginDraft(workspaceId: "workspace")
  try controller.updateDraft(workspaceId: "workspace", tree: edited)
  controller.synchronize(
    workspaceId: "workspace", confirmed: PaneLayoutState(tree: two, mode: .custom))
  #expect(controller.presentation(for: "workspace")?.draftTree == pruned)
  // The drag goes on from the tree that it began with.
  try controller.updateDraft(workspaceId: "workspace", tree: edited)
  try controller.commitDraft(workspaceId: "workspace")
  await expectEventually { probe.requests.count == 1 }
  #expect(probe.requests[0].state.tree == pruned)
  probe.succeedNext()
  await expectEventually { controller.presentation(for: "workspace")?.isPersisting == false }

  controller.synchronize(
    workspaceId: "workspace", confirmed: PaneLayoutState(tree: three, mode: .custom))
  try controller.commit(tree: three, workspaceId: "workspace")
  await expectEventually { probe.requests.count == 2 }
  try controller.commit(tree: edited, workspaceId: "workspace")
  controller.synchronize(
    workspaceId: "workspace", confirmed: PaneLayoutState(tree: two, mode: .custom))
  probe.succeedNext()
  await expectEventually { probe.requests.count == 3 }
  #expect(probe.requests[2].state.tree == pruned)
}

@Test @MainActor
func responseFromARemovedWorkspaceCannotStopItsReplacementWorker() async throws {
  let probe = PaneLayoutPersistProbe()
  let controller = PaneLayoutController(persist: probe.persist)
  let initial = horizontalTree("a", "b")
  let abandoned = verticalTree("a", "b")
  let replacement = verticalTree("b", "a")
  controller.synchronize(
    workspaceId: "workspace", confirmed: PaneLayoutState(tree: initial, mode: .automatic))

  try controller.commit(tree: abandoned, workspaceId: "workspace")
  await expectEventually { probe.requests.count == 1 }
  controller.remove(workspaceId: "workspace")
  controller.synchronize(
    workspaceId: "workspace", confirmed: PaneLayoutState(tree: initial, mode: .automatic))
  try controller.commit(tree: replacement, workspaceId: "workspace")
  await expectEventually { probe.requests.count == 2 }

  probe.succeedNext()
  await Task.yield()
  let whileReplacementPersists = try #require(controller.presentation(for: "workspace"))
  #expect(whileReplacementPersists.isPersisting)
  #expect(whileReplacementPersists.displayed.tree == replacement)
  #expect(whileReplacementPersists.pendingCommitCount == 1)

  probe.succeedNext()
  await expectEventually { controller.presentation(for: "workspace")?.isPersisting == false }
  #expect(controller.presentation(for: "workspace")?.confirmed.tree == replacement)
}

@Test @MainActor
func reportPaneLayoutFailureReportsMatchingWorkspaceAndClearsIt() async throws {
  let client = EngineClient(socket: "/tmp/pane-layout-failure.sock")
  client.requestStub = { _, _ in throw ClientFailure.remote("internal_error", "refused") }
  let initial = horizontalTree("a", "b")
  client.paneLayouts.synchronize(
    workspaceId: "workspace", confirmed: PaneLayoutState(tree: initial, mode: .custom))
  try client.paneLayouts.commit(tree: verticalTree("b", "a"), workspaceId: "workspace")
  await expectEventually { client.paneLayouts.failure != nil }

  #expect(!client.reportPaneLayoutFailure(for: "other"))
  #expect(client.problem == nil)
  #expect(client.paneLayouts.failure != nil)

  #expect(client.reportPaneLayoutFailure(for: "workspace"))
  #expect(client.problem == PaneLayoutCommitFailure.userMessage)
  #expect(client.paneLayouts.failure == nil)
}

@Test @MainActor
func switchingEditorTabsDoesNotPoisonThePreviousTabAsClosed() async throws {
  let client = EngineClient(socket: "/tmp/editor-tab-switch.sock")
  let t1 = terminalPane("t1")
  let e1 = terminalPane("e1", mode: .editor)
  let e2 = terminalPane("e2", mode: .editor)
  client.panes = [t1, e1, e2]
  client.editorWorkspace.tabs["workspace"] = [
    EditorTab(paneId: "e1", fileId: "f1", path: "a.swift", preview: false),
    EditorTab(paneId: "e2", fileId: "f2", path: "b.swift", preview: false),
  ]
  client.activateEditorTab("e1")
  let first = try workspace(layout: PaneLayoutState(tree: mixedTree("t1", "e1"), mode: .custom))
  let second = try workspace(layout: PaneLayoutState(tree: mixedTree("t1", "e2"), mode: .custom))
  client.synchronizePaneLayout(first)

  client.activateEditorTab("e2")
  client.synchronizePaneLayout(second)

  client.activateEditorTab("e1")
  let live = client.layoutPanes(client.panes)
  _ = try client.paneLayouts.beginDraft(
    workspaceId: "workspace", livePanes: live, sizing: testSizing)
  let resized = mixedTree("t1", "e1", weights: (2, 1))
  try client.paneLayouts.updateDraft(workspaceId: "workspace", tree: resized)
  #expect(client.paneLayouts.presentation(for: "workspace")?.draftTree == resized)
}

@Test @MainActor
func paneCreatedMidDragOnClientIsIncludedInSentLayout() async throws {
  let client = EngineClient(socket: "/tmp/pane-opened-mid-drag.sock")
  var sentLayouts: [PaneLayoutState] = []
  let initial = horizontalTree("a", "b")
  client.panes = [terminalPane("a"), terminalPane("b")]
  client.synchronizePaneLayout(try workspace(layout: PaneLayoutState(tree: initial, mode: .custom)))
  client.requestStub = { method, params in
    #expect(method == .workspaceLayoutSet)
    let state = PaneLayoutState(workspaceLayout: params["layout"])
    sentLayouts.append(state)
    let saved = try workspace(layout: state)
    return try .encoded(WorkspaceLayoutSetResult(workspace: saved))
  }

  _ = try client.paneLayouts.beginDraft(
    workspaceId: "workspace", livePanes: client.layoutPanes(client.panes), sizing: testSizing)
  client.upsertPane(terminalPane("c"))
  try client.paneLayouts.updateDraft(
    workspaceId: "workspace", tree: weightedHorizontalTree("a", "b"))
  try client.paneLayouts.commitDraft(workspaceId: "workspace")
  await expectEventually { sentLayouts.count == 1 }

  #expect(Set(sentLayouts[0].tree?.paneIdsInCanonicalOrder ?? []) == ["a", "b", "c"])
}

@MainActor
private final class PaneLayoutPersistProbe {
  struct Request {
    var workspaceId: String
    var state: PaneLayoutState
  }

  private(set) var requests: [Request] = []
  private var continuations: [CheckedContinuation<PaneLayoutState, Error>] = []

  func persist(workspaceId: String, state: PaneLayoutState) async throws -> PaneLayoutState {
    requests.append(Request(workspaceId: workspaceId, state: state))
    return try await withCheckedThrowingContinuation { continuation in
      continuations.append(continuation)
    }
  }

  func succeedNext() {
    let continuation = continuations.removeFirst()
    let requestIndex = requests.count - continuations.count - 1
    continuation.resume(returning: requests[requestIndex].state)
  }

  func failNext(_ error: Error) {
    continuations.removeFirst().resume(throwing: error)
  }
}

private enum PaneLayoutProbeError: LocalizedError {
  case refused

  var errorDescription: String? { "layout refused" }
}

@MainActor
private func expectEventually(
  attempts: Int = 1_000, _ condition: @MainActor () -> Bool,
  sourceLocation: SourceLocation = #_sourceLocation
) async {
  for _ in 0..<attempts {
    if condition() { return }
    await Task.yield()
  }
  Issue.record("Condition did not become true", sourceLocation: sourceLocation)
}

private func horizontalTree(_ first: String, _ second: String) -> PaneLayoutTree {
  splitTree(axis: .horizontal, first: first, second: second)
}

private func verticalTree(_ first: String, _ second: String) -> PaneLayoutTree {
  splitTree(axis: .vertical, first: first, second: second)
}

private func weightedHorizontalTree(_ first: String, _ second: String) -> PaneLayoutTree {
  .split(
    PaneLayoutSplit(
      axis: .horizontal,
      children: [
        PaneLayoutBranch(
          weight: 2, tree: .leaf(PaneLayoutLeaf(paneId: first, kind: .terminal))),
        PaneLayoutBranch(
          weight: 1, tree: .leaf(PaneLayoutLeaf(paneId: second, kind: .terminal))),
      ]))
}

private func splitTree(
  axis: PaneLayoutAxis, first: String, second: String
) -> PaneLayoutTree {
  .split(
    PaneLayoutSplit(
      axis: axis,
      children: [
        PaneLayoutBranch(tree: .leaf(PaneLayoutLeaf(paneId: first, kind: .terminal))),
        PaneLayoutBranch(tree: .leaf(PaneLayoutLeaf(paneId: second, kind: .terminal))),
      ]))
}

private var testSizing: PaneLayoutSizingPolicy {
  PaneLayoutSizingPolicy(
    floors: [
      .terminal: PaneLayoutSize(width: 300, height: 180),
      .editor: PaneLayoutSize(width: 500, height: 400),
    ],
    gaps: PaneLayoutGaps(horizontal: 18, vertical: 18))
}

private func terminalPane(_ paneId: String, mode: PaneMode = .terminal) -> Pane {
  Pane(
    paneId: paneId, workspaceId: "workspace", name: paneId, cwd: "/workspace", mode: mode,
    state: .idle, source: .protocol, confidence: 1, phrase: "Ready", generation: 1, cols: 80,
    rows: 24, record: false)
}

private func mixedTree(
  _ terminal: String, _ editor: String, weights: (Double, Double) = (1, 1)
) -> PaneLayoutTree {
  .split(
    PaneLayoutSplit(
      axis: .horizontal,
      children: [
        PaneLayoutBranch(
          weight: weights.0, tree: .leaf(PaneLayoutLeaf(paneId: terminal, kind: .terminal))),
        PaneLayoutBranch(
          weight: weights.1, tree: .leaf(PaneLayoutLeaf(paneId: editor, kind: .editor))),
      ]))
}

private func workspace(layout: PaneLayoutState) throws -> Workspace {
  Workspace(
    workspaceId: "workspace", name: "Workspace", path: "/workspace",
    layout: try .encoded(layout.envelope()))
}

@MainActor
private func unstoredAutomaticWorkspace() -> (PaneLayoutPersistProbe, PaneLayoutController) {
  let probe = PaneLayoutPersistProbe()
  let controller = PaneLayoutController(persist: probe.persist)
  controller.synchronize(
    workspaceId: "workspace", confirmed: PaneLayoutState(tree: nil, mode: .automatic))
  return (probe, controller)
}
