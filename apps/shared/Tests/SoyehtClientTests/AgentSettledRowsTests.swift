import Foundation
import SoyehtProtocol
import SwiftUI
import Testing

@testable import SoyehtClient

/// The settled rows of a transcript are the same view while none of them changed, so SwiftUI skips
/// them for a chunk that streams into the newest row; they are another view when one changed.

private func reply(_ seq: Int, _ text: String, complete: Bool = true, owner: String? = nil)
  -> TranscriptMessage
{
  TranscriptMessage(
    localId: "m\(seq)", generation: 1, seq: "\(seq)", role: .assistant, kind: .message,
    text: text, complete: complete, subagentId: owner)
}

private func runRow(_ seq: Int, _ status: SubagentStatus) -> TranscriptMessage {
  TranscriptMessage(
    localId: "m\(seq)", generation: 1, seq: "\(seq)", role: .assistant, kind: .subagent, text: "",
    complete: status != .running,
    subagent: SubagentRun(subagentId: "alpha", name: "Alpha", task: "t", status: status))
}

@MainActor private func settled(_ view: AgentPaneView, workspace: String = "w")
  -> AgentSettledRows
{
  let entries = AgentTranscriptGrouping.entries(view.messages)
  return AgentSettledRows(
    entries: Array(entries.dropLast()),
    snapshot: TranscriptSnapshot(view: view, workspaceId: workspace), style: .standard,
    row: { _ in AnyView(EmptyView()) })
}

@MainActor private func transcript(_ messages: [TranscriptMessage]) -> AgentPaneView {
  var view = AgentPaneView()
  for message in messages { view.merge(message) }
  return view
}

@MainActor @Test func aChunkIntoTheNewestRowLeavesTheSettledRowsTheSame() {
  var view = transcript([reply(1, "a"), reply(2, "b"), reply(3, "stream", complete: false)])
  let before = settled(view)
  view.merge(reply(3, "stream more", complete: false))
  #expect(settled(view) == before)
}

@MainActor @Test func aSettledRowThatChangedMakesThemAnotherView() {
  var view = transcript([reply(1, "a"), reply(2, "b"), reply(3, "stream", complete: false)])
  let before = settled(view)
  view.merge(reply(2, "b edited"))
  #expect(settled(view) != before)
}

@MainActor @Test func aRowThatArrivesAndAnotherWorkspaceMakeThemAnotherView() {
  var view = transcript([reply(1, "a"), reply(2, "b")])
  let before = settled(view)
  view.merge(reply(3, "c"))
  #expect(settled(view) != before)
  #expect(settled(view, workspace: "other") != settled(view))
}

@MainActor @Test func aSubagentRowThatChangedMakesThemAnotherView() {
  var view = transcript([
    reply(1, "start"), runRow(2, .running), reply(3, "inside", owner: "alpha"),
    reply(4, "tail", complete: false),
  ])
  let before = settled(view)
  view.merge(runRow(2, .completed))
  #expect(settled(view) != before)
}

@MainActor @Test func aRowThatArrivesChangesTheLastBlockAndNoneBefore() {
  var view = transcript((1...40).map { reply($0, "row \($0)") })
  let before = settled(view)
  view.merge(reply(41, "one more"))
  let after = settled(view)
  #expect(before.blocks.count == 3 && after.blocks.count == 3)
  #expect(before.blocks[0].keys == after.blocks[0].keys)
  #expect(before.blocks[1].keys == after.blocks[1].keys)
  #expect(before.blocks[2].keys != after.blocks[2].keys)
}
