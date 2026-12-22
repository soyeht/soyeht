import SoyehtProtocol
import Testing

@testable import SoyehtClient

private func row(_ id: String, _ kind: TranscriptKind = .message, lines: Int = 1)
  -> AgentTranscriptEntry
{
  .message(
    TranscriptMessage(
      localId: id, generation: 1, seq: id, role: .assistant, kind: kind,
      text: Array(repeating: "A line.", count: lines).joined(separator: "\n"), complete: true))
}

/// The index of the first row laid out with its real height; the last of `rows` is the newest.
private func start(_ rows: [AgentTranscriptEntry]) -> Int { AgentTranscriptTail.start(rows) }

@Test func theRowsOfAShortTranscriptAreAllLaidOutExactly() {
  #expect(start([]) == 0)
  #expect(start([row("1"), row("2", .thought), row("3", lines: 5)]) == 0)
}

@Test func theReplyBeforeAShortNewTurnStaysExactSoTheViewIsNeverEmptyWhileItStarts() {
  // Recorded mid-stream: with the newest row alone outside the lazy stack, the lines above a new
  // turn's thought were not drawn.
  var rows = (1...40).map { row("old\($0)", lines: 3) }
  rows.append(row("reply", lines: 60))
  rows.append(row("usage", .usage))
  rows.append(row("prompt"))
  rows.append(row("thought", .thought))
  let exact = start(rows)
  #expect(exact <= rows.count - 4, "the reply before the turn is exact")
  #expect(exact > 0, "and the oldest rows stay lazy")
}

@Test func aReplyThatFillsTheViewByItselfLeavesTheRowsBeforeItLazy() {
  let rows =
    (1...20).map { row("old\($0)", lines: 3) } + [row("reply", lines: 200), row("usage", .usage)]
  #expect(start(rows) == 20)
}

@Test func manyShortRowsAreLaidOutExactlyOnlyUpToTheirBound() {
  let rows = (1...500).map { row("tool\($0)", .tool) }
  #expect(start(rows) == rows.count - 1 - AgentTranscriptTail.rows)
}

@Test func aLongLineCountsAsTheLinesItWrapsInto() {
  let long = AgentTranscriptEntry.message(
    TranscriptMessage(
      localId: "long", generation: 1, seq: "long", role: .assistant, kind: .message,
      text: String(repeating: "word ", count: 2000), complete: true))
  #expect(start([row("1"), row("2"), long, row("newest")]) == 2)
}

@Test func aUsageReportDrawsNoLineAndAThoughtOrAToolCallDrawsOne() {
  let usage = (1...10).map { row("usage\($0)", .usage) }
  let rows =
    [row("first"), row("reply", lines: AgentTranscriptTail.lines - 2)] + usage
    + [row("thought", .thought, lines: 40), row("newest")]
  // The thought is folded (one line) and the usage reports are not drawn: the reply and the
  // line before it are needed. A line for each report, or the thought's 40, would do with less.
  #expect(start(rows) == 0)
}

@Test func theBoundaryStaysWhileTheNewestRowStreamsAndMovesWhenARowIsAdded() {
  let settled = (1...60).map { row("old\($0)", lines: 3) }
  let first = start(settled + [row("reply")])
  #expect(start(settled + [row("reply", lines: 40)]) == first)
  #expect(start(settled + [row("reply", lines: 400)]) == first)
  #expect(start(settled + [row("reply", lines: 400), row("tool", .tool)]) > first)
}
