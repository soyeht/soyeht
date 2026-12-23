import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// The index of the first row laid out with its real height; the last of `rows` is the newest.
private func start(_ rows: [AgentTranscriptEntry]) -> Int { AgentTranscriptTail.start(rows) }

@Test func theRowsOfAShortTranscriptAreAllLaidOutExactly() {
  #expect(start([]) == 0)
  #expect(
    start([transcriptRow("1"), transcriptRow("2", .thought), transcriptRow("3", lines: 5)]) == 0)
}

@Test func theReplyBeforeAShortNewTurnStaysExactSoTheViewIsNeverEmptyWhileItStarts() {
  // Recorded mid-stream: with the newest row alone outside the lazy stack, the lines above a new
  // turn's thought were not drawn.
  var rows = (1...40).map { transcriptRow("old\($0)", lines: 3) }
  rows.append(transcriptRow("reply", lines: 60))
  rows.append(transcriptRow("usage", .usage))
  rows.append(transcriptRow("prompt"))
  rows.append(transcriptRow("thought", .thought))
  let exact = start(rows)
  #expect(exact <= rows.count - 4, "the reply before the turn is exact")
  #expect(exact > 0, "and the oldest rows stay lazy")
}

@Test func aReplyThatFillsTheViewByItselfLeavesTheRowsBeforeItLazy() {
  let rows =
    (1...20).map { transcriptRow("old\($0)", lines: 3) } + [
      transcriptRow("reply", lines: 200), transcriptRow("usage", .usage),
    ]
  #expect(start(rows) == 20)
}

@Test func manyShortRowsAreLaidOutExactlyOnlyUpToTheirBound() {
  let rows = (1...500).map { transcriptRow("tool\($0)", .tool) }
  #expect(start(rows) == rows.count - 1 - AgentTranscriptTail.rows)
}

@Test func aLongLineCountsAsTheLinesItWrapsInto() {
  let long = AgentTranscriptEntry.message(
    TranscriptMessage(
      localId: "long", generation: 1, seq: "long", role: .assistant, kind: .message,
      text: String(repeating: "word ", count: 2000), complete: true))
  #expect(start([transcriptRow("1"), transcriptRow("2"), long, transcriptRow("newest")]) == 2)
}

@Test func aUsageReportDrawsNoLineAndAThoughtOrAToolCallDrawsOne() {
  let usage = (1...10).map { transcriptRow("usage\($0)", .usage) }
  let rows =
    [transcriptRow("first"), transcriptRow("reply", lines: AgentTranscriptTail.lines - 2)] + usage
    + [transcriptRow("thought", .thought, lines: 40), transcriptRow("newest")]
  // The thought is folded (one line) and the usage reports are not drawn: the reply and the
  // line before it are needed. A line for each report, or the thought's 40, would do with less.
  #expect(start(rows) == 0)
}

@Test func theBoundaryStaysWhileTheNewestRowStreamsAndMovesWhenARowIsAdded() {
  let settled = (1...60).map { transcriptRow("old\($0)", lines: 3) }
  let first = start(settled + [transcriptRow("reply")])
  #expect(start(settled + [transcriptRow("reply", lines: 40)]) == first)
  #expect(start(settled + [transcriptRow("reply", lines: 400)]) == first)
  #expect(
    start(settled + [transcriptRow("reply", lines: 400), transcriptRow("tool", .tool)]) > first)
}
