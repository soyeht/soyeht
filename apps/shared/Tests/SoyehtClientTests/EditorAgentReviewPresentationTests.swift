import SoyehtProtocol
import Testing

@testable import SoyehtClient

@Test func agentReviewProjectsAuthorshipSummaryAndBoundedGutterAnchors() {
  let author = FileAuthor(
    actor: Actor(role: .agent, client: "fixture", paneId: "agent-1"), name: "Worker")
  let event = EditorReviewRequestedEvent(
    eventId: "1", at: "2026-09-13T04:00:00Z", fileId: "file-1", revision: "7",
    paneId: "agent-1",
    hunks: [
      DiffHunk(
        hunkId: "replace", oldStart: 3, oldLines: 1, newStart: 3, newLines: 1,
        lines: [
          DiffLine(kind: .removed, oldLine: 3, text: "old", author: author),
          DiffLine(kind: .added, newLine: 3, text: "new value", author: author),
        ]),
      DiffHunk(
        hunkId: "delete", oldStart: 8, oldLines: 1, newStart: 8, newLines: 0,
        lines: [DiffLine(kind: .removed, oldLine: 8, text: "gone")]),
    ])

  let presentation = EditorAgentReviewPresentation(event, fallbackName: "Fallback")

  #expect(presentation.revision == "7")
  #expect(presentation.paneId == "agent-1")
  #expect(presentation.lines == Set([3, 8]))
  #expect(presentation.hunks[0].authorName == "Worker")
  #expect(presentation.hunks[0].changedLineCount == 2)
  #expect(presentation.hunks[0].summary == "old")
  #expect(presentation.hunks[1].authorName == "Fallback")
}

@Test func agentReviewMarksEveryChangedLineAndClampsTrailingDeletion() {
  let author = FileAuthor(
    actor: Actor(role: .agent, client: "fixture", paneId: "agent-1"), name: "Worker")
  let event = EditorReviewRequestedEvent(
    eventId: "2", at: "2026-09-13T04:01:00Z", fileId: "file-1", revision: "8",
    paneId: "agent-1",
    hunks: [
      DiffHunk(
        hunkId: "multi", oldStart: 1, oldLines: 2, newStart: 1, newLines: 3,
        lines: [
          DiffLine(kind: .removed, oldLine: 1, text: "a", author: author),
          DiffLine(kind: .added, newLine: 1, text: "a1", author: author),
          DiffLine(kind: .added, newLine: 2, text: "a2", author: author),
          DiffLine(kind: .added, newLine: 3, text: "a3", author: author),
        ]),
      DiffHunk(
        hunkId: "tail-delete", oldStart: 6, oldLines: 1, newStart: 6, newLines: 0,
        lines: [DiffLine(kind: .removed, oldLine: 6, text: "last", author: author)]),
    ])

  let presentation = EditorAgentReviewPresentation(event)

  #expect(presentation.lines == Set([1, 2, 3, 6]))
  #expect(presentation.gutterLines(lineCount: 6) == Set([1, 2, 3, 5]))
  #expect(presentation.gutterLines(lineCount: 0).isEmpty)
}

@Test func agentReviewPureDeletionWithLeadingContextTargetsMarkedLine() {
  let event = EditorReviewRequestedEvent(
    eventId: "3", at: "2026-09-13T04:02:00Z", fileId: "file-1", revision: "9",
    paneId: "agent-1",
    hunks: [
      DiffHunk(
        hunkId: "mid-delete", oldStart: 10, oldLines: 5, newStart: 10, newLines: 4,
        lines: [
          DiffLine(kind: .context, oldLine: 10, newLine: 10, text: "ctx 10"),
          DiffLine(kind: .context, oldLine: 11, newLine: 11, text: "ctx 11"),
          DiffLine(kind: .context, oldLine: 12, newLine: 12, text: "ctx 12"),
          DiffLine(kind: .removed, oldLine: 13, text: "deleted"),
          DiffLine(kind: .context, oldLine: 14, newLine: 13, text: "ctx 13"),
        ])
    ])

  let presentation = EditorAgentReviewPresentation(event)

  #expect(presentation.lines == Set([13]))
  #expect(presentation.hunks.map(\.line) == [13])
}
