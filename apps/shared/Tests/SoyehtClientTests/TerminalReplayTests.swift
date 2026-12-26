import Foundation
import SoyehtProtocol
import SwiftTerm
import Testing

@testable import SoyehtClient

private func streamInfo() -> StreamInfo {
  StreamInfo(
    streamId: "stream-a", paneId: "pane-a", generation: 1,
    firstRetainedOffset: "0", nextOffset: "0", binaryPaneRef: 2)
}

@Test func aStreamIsReplayingBetweenReplayStartAndReplayDone() throws {
  var streams = TerminalStreamReplica()
  try streams.install(paneId: "pane-a", info: streamInfo())
  #expect(!streams.isReplaying("pane-a"))

  _ = try streams.start(
    StreamReplayStartEvent(
      streamId: "stream-a", generation: 1, fromOffset: "0", toOffset: "0", reset: true))
  #expect(streams.isReplaying("pane-a"))
  #expect(!streams.isReplaying("pane-b"))

  _ = try streams.finish(StreamReplayDoneEvent(streamId: "stream-a", nextOffset: "0"))
  #expect(!streams.isReplaying("pane-a"))
}

@Test func aStreamThatIsRemovedMidReplayIsNoLongerReplaying() throws {
  var streams = TerminalStreamReplica()
  try streams.install(paneId: "pane-a", info: streamInfo())
  _ = try streams.start(
    StreamReplayStartEvent(
      streamId: "stream-a", generation: 1, fromOffset: "0", toOffset: "0", reset: true))
  streams.remove("pane-a")
  #expect(!streams.isReplaying("pane-a"))
}

@MainActor @Test func aReplayedCopyRequestAndBellNeverFireWhileLiveOnesDo() {
  let client = EngineClient(socket: "/tmp/sn-render-only/engine.sock")
  var copied: [String] = []
  var bells = 0
  var replaying = true
  let host = TerminalHost(
    client: client, acceptsInput: true, ringBell: { bells += 1 },
    writeClipboard: { text, _ in copied.append(text) }, isReplaying: { replaying })
  let view = TerminalView(frame: .zero)
  host.attach(view, refresh: false)
  // OSC 52 write of base64("copied text") terminated by BEL, plus a standalone BEL.
  let copySeq = Array("\u{1b}]52;c;Y29waWVkIHRleHQ=\u{07}".utf8)
  let bellSeq = Array("\u{07}".utf8)

  host.clipboardCopy(source: view, content: Data("direct".utf8))
  view.feed(byteArray: copySeq[...])
  view.feed(byteArray: bellSeq[...])
  #expect(copied.isEmpty && bells == 0)

  replaying = false
  host.clipboardCopy(source: view, content: Data("direct".utf8))
  view.feed(byteArray: copySeq[...])
  view.feed(byteArray: bellSeq[...])
  #expect(copied == ["direct", "copied text"] && bells == 1)
}
