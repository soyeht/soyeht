import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// A load an engine event starts is a load nobody asked for: when its request times out it raises
/// no modal over the window, whichever event started it (`settleUnrequested`). A person's own
/// request still does. The engine here times out every request, as a busy host does.

private let at = "2026-12-10T00:00:00Z"

@MainActor private func timingOut() -> EngineClient {
  let client = EngineClient(socket: "/tmp/event-load-timeout/engine.sock")
  client.connected = true
  client.upsertPane(PaneLayoutFixture.pane("a", workspace: "w", mode: .agent))
  client.agentPanes["a"] = AgentPaneView()
  client.requestStub = { method, _ in throw ClientFailure.requestTimeout(method.rawValue) }
  return client
}

@MainActor private func settled(_ client: EngineClient, failures: Int = 1) async {
  for _ in 0..<2000 where client.quietFailures < failures {
    try? await Task.sleep(for: .milliseconds(5))
  }
}

@MainActor private func expectQuiet(_ client: EngineClient, failures: Int = 1) async {
  await settled(client, failures: failures)
  #expect(client.quietFailures == failures)
  #expect(client.problem == nil)
}

@MainActor @Test func theSkillsListReadAfterASkillsChangedEventRaisesNoAlertOnATimeout()
  async throws
{
  let client = timingOut()
  client.slashSources.skills[""] = SkillsListResult(items: [], userDirectory: "/skills")
  try client.applySlashEvent(.skillsChanged, .encoded(SkillsChangedEvent(scope: .user)))
  await expectQuiet(client)
}

@MainActor @Test func theCommandsReadAfterACommandsChangedEventRaisesNoAlertOnATimeout()
  async throws
{
  let client = timingOut()
  client.slashSources.commands["a"] = []
  try client.applySlashEvent(
    .paneCommandsChanged, .encoded(PaneCommandsChangedEvent(eventId: "1", at: at, paneId: "a")))
  await expectQuiet(client)
}

@MainActor private func taskEvent(_ name: EventName) throws -> JsonValue {
  switch name {
  case .taskMoved:
    try .encoded(
      TaskMovedEvent(
        eventId: "1", at: at, workspaceId: "w", taskId: "t", actor: "a", from: .todo,
        to: .in_progress, reason: "r"))
  case .taskClaimed:
    try .encoded(
      TaskClaimedEvent(eventId: "1", at: at, workspaceId: "w", taskId: "t", paneId: "a", attempt: 1)
    )
  case .taskReleased:
    try .encoded(
      TaskReleasedEvent(
        eventId: "1", at: at, workspaceId: "w", taskId: "t", reason: "r", attempt: 1))
  case .taskBlocked:
    try .encoded(
      TaskBlockedEvent(
        eventId: "1", at: at, workspaceId: "w", taskId: "t", kind: BlockingKind.allCases[0],
        reason: "r"))
  case .taskUnblocked:
    try .encoded(
      TaskUnblockedEvent(eventId: "1", at: at, workspaceId: "w", taskId: "t", reason: "r"))
  default:
    try .encoded(
      TaskUpdatedEvent(eventId: "1", at: at, workspaceId: "w", taskId: "t", version: 2))
  }
}

@MainActor
@Test(
  arguments: [
    EventName.taskMoved, .taskClaimed, .taskReleased, .taskBlocked, .taskUnblocked, .taskUpdated,
  ])
func theTaskReadAfterATaskEventRaisesNoAlertOnATimeout(_ name: EventName) async throws {
  let client = timingOut()
  try client.applyTaskEvent(name, taskEvent(name))
  await expectQuiet(client)
}

@MainActor @Test func aTaskReadAfterAnEventThatTheEngineRefusesStillRaisesTheAlert() async throws {
  let client = timingOut()
  client.requestStub = { _, _ in throw ClientFailure.remote("internal_error", "Engine failed") }
  try client.applyTaskEvent(.taskUpdated, taskEvent(.taskUpdated))
  for _ in 0..<2000 where client.problem == nil { try await Task.sleep(for: .milliseconds(5)) }
  #expect(client.problem == "Engine failed")
  #expect(client.quietFailures == 0)
}

@MainActor private func editorFile() -> FileDocument {
  FileDocument(
    fileId: "file-1", paneId: "editor-pane", workspaceId: "w",
    path: "main.swift", language: .swift, revision: "1", diskRevision: "1",
    lineCount: 1, byteCount: "10", dirty: false, conflicted: false, watching: true)
}

@MainActor @Test(arguments: [EventName.fileChangedOnDisk, .fileSaved])
func theReloadOfAFileAfterAnEditorEventRaisesNoAlertOnATimeout(_ name: EventName) async throws {
  let client = timingOut()
  let file = editorFile()
  var view = EditorFileView(file: file)
  view.viewport = FileReadResult(
    file: file, source: .buffer, fromLine: 0, toLine: 1,
    lines: [EditorLine(line: 0, text: "x", highlights: [])])
  client.editorFiles[file.fileId] = view
  let params: JsonValue =
    name == .fileSaved
    ? try .encoded(
      FileSavedEvent(
        eventId: "1", at: at, file: file,
        by: FileAuthor(actor: Actor(role: .agent, client: "fixture", paneId: "a"), name: "W")))
    : try .encoded(
      FileChangedOnDiskEvent(
        eventId: "1", at: at, fileId: file.fileId, diskRevision: "2", changedLines: []))
  try client.applyEditorEvent(name, params)
  await expectQuiet(client)
}

@MainActor @Test func theReloadOfADocumentAfterAWritingEventRaisesNoAlertOnATimeout() async throws {
  let client = timingOut()
  let file = editorFile()
  let document = WritingDocument(
    file: file, kind: .text, section: .texts, sidecarRevision: "0", font: .reading_serif,
    focusMode: false, fullWidth: false)
  client.editorFiles[file.fileId] = EditorFileView(file: file)
  client.writingDocuments[file.fileId] = WritingDocumentView(
    document: document,
    structure: WritingStructureResult(
      document: document, slides: [], scenes: [], elements: [], variants: [], beats: [],
      wordCount: 0, truncated: false))
  try client.applyWritingEvent(
    .encoded(
      WritingChangedEvent(
        eventId: "1", at: at, fileId: file.fileId, paneId: "editor-pane", revision: "2",
        sidecarRevision: "1")))
  await expectQuiet(client)
}

@MainActor @Test func theTranscriptReadAfterADeliveredPromptRaisesNoAlertAndTheNextViewReadsIt()
  async throws
{
  let client = timingOut()
  var transcriptReads = 0
  client.requestStub = { method, _ in
    switch method {
    case .panePrompt: return .object([:])
    case .paneTranscript:
      transcriptReads += 1
      if transcriptReads == 1 { throw ClientFailure.requestTimeout(method.rawValue) }
      return try .encoded(PaneTranscriptResult(items: [], nextCursor: nil))
    default: return try .encoded(PaneQueueListResult(items: [], draft: false))
    }
  }
  let drafts = AgentPromptDrafts()
  drafts.set("review the diff", for: "a")
  drafts.submit("a", to: client, expanding: { $0 })
  await expectQuiet(client)
  #expect(drafts.text(for: "a").isEmpty, "the prompt was delivered: the composer stays empty")
  #expect(client.agentPanes.isStale("a"), "the read that failed is made again")

  client.agentPaneShown(AgentPaneViewer(), "a", true)
  for _ in 0..<2000 where client.agentPanes.isStale("a") {
    try await Task.sleep(for: .milliseconds(5))
  }
  #expect(transcriptReads == 2)
  #expect(!client.agentPanes.isStale("a"))
}

@MainActor @Test func aQuietFailureIsLoggedOnceForEachKindOfFailure() {
  let client = timingOut()
  client.settleUnrequested(ClientFailure.requestTimeout("x"), kind: "k", key: "p")
  client.settleUnrequested(ClientFailure.disconnected, kind: "k", key: "p")
  #expect(client.quietFailures == 2)
  #expect(ClientFailure.requestTimeout("x").kindName != ClientFailure.disconnected.kindName)
}
