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

@MainActor private func settled(
  _ view: AgentPaneView, workspace: String = "w", open: [AgentRowDisclosure] = []
) -> AgentSettledRows {
  let entries = AgentTranscriptGrouping.entries(view.messages)
  return AgentSettledRows(
    entries: Array(entries.dropLast()),
    snapshot: TranscriptSnapshot(view: view, workspaceId: workspace, workspaceRoot: nil),
    style: .standard, open: open, row: { _ in AnyView(EmptyView()) })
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

@MainActor @Test func aRowThePersonOpenedOrClosedMakesThemAnotherView() {
  let view = transcript([reply(1, "a"), reply(2, "b")])
  var disclosure = AgentRowDisclosure()
  disclosure.toggle("m1")
  #expect(settled(view, open: [disclosure]) != settled(view, open: [AgentRowDisclosure()]))
}

#if os(macOS)
  import AppKit

  @MainActor private final class Opener {
    var toggle: (() -> Void)?
  }

  /// A settled thought as the conversation draws it, with the state the conversation holds.
  private struct SettledThought: View {
    let view: AgentPaneView
    let opener: Opener
    @State private var thoughts = AgentRowDisclosure()

    var body: some View {
      ScrollView {
        LazyVStack {
          AgentSettledRows(
            entries: AgentTranscriptGrouping.entries(view.messages),
            snapshot: TranscriptSnapshot(view: view, workspaceId: "w", workspaceRoot: nil),
            style: .standard, open: [thoughts],
            row: { entry in
              guard case .message(let message) = entry else { return AnyView(EmptyView()) }
              return AnyView(
                AgentTranscriptRow(
                  message: message, revision: 1, workspaceId: "w", workspaceRoot: nil,
                  style: .standard, thoughts: $thoughts
                ).equatable())
            })
        }
      }
      .onAppear {
        let thoughts = $thoughts
        opener.toggle = { thoughts.wrappedValue.toggle("m1") }
      }
    }
  }

  @MainActor @Test func aSettledThoughtOpensAndClosesWhenItsStateChanges() async throws {
    let thought = TranscriptMessage(
      localId: "m1", generation: 1, seq: "1", role: .assistant, kind: .thought,
      text: Array(repeating: "A line of thought.", count: 8).joined(separator: "\n"), complete: true
    )
    let opener = Opener()
    let host = NSHostingView(
      rootView: SettledThought(view: transcript([thought]), opener: opener)
        .frame(width: 520, height: 520))
    host.frame = CGRect(x: 0, y: 0, width: 520, height: 520)
    let window = NSWindow(
      contentRect: host.frame, styleMask: .borderless, backing: .buffered, defer: false)
    window.contentView = host

    func document(_ view: NSView) -> NSView? {
      if let scroll = view as? NSScrollView { return scroll.documentView }
      return view.subviews.lazy.compactMap(document).first
    }
    func height(_ expected: (CGFloat) -> Bool) async throws -> CGFloat {
      var value: CGFloat = 0
      for _ in 0..<TestDeadline.leastPolls {
        host.layoutSubtreeIfNeeded()
        try await Task.sleep(for: .milliseconds(20))
        value = document(host)?.frame.height ?? 0
        if value > 0 && expected(value) { break }
      }
      return value
    }

    let closed = try await height { _ in true }
    for _ in 1...2 {
      opener.toggle?()
      #expect(try await height { $0 > closed + 80 } > closed + 80, "opened")
      opener.toggle?()
      #expect(try await height { $0 == closed } == closed, "closed")
    }
  }
#endif
