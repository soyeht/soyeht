#if os(macOS)
  import AppKit
  import SoyehtProtocol
  import SwiftUI
  import Testing

  @testable import SoyehtClient
  @testable import SoyehtTheme

  /// In a pane too short for everything, the rows that wait take the transcript's room: a notice
  /// that nothing has arrived yet put the message it is about out of sight. These tests draw the
  /// real conversation and read whether the message is in the picture.
  @MainActor @Suite struct AgentConversationRoomTests {
    private static let width: CGFloat = 420
    private static let sent = "reply with three short sentences"
    private static let other = "count every file in this folder"

    /// The conversation after a long reply and one sent message, `height` tall.
    private func picture(
      sent: String = Self.sent, height: CGFloat, silent: Bool = true, queued: String? = nil,
      asks: Bool = false
    ) throws -> NSBitmapImageRep {
      let paneId = PaneInteriorFixture.paneId
      let client = PaneInteriorFixture.client(messages: [
        PaneInteriorFixture.message(
          "1", role: .assistant, text: (1...20).map { "Line \($0)." }.joined(separator: "\n\n")),
        PaneInteriorFixture.message("2", role: .user, text: sent),
      ])
      if !asks { client.agentPanes[paneId]?.permission = nil }
      client.agentPanes[paneId]?.queue = [queued].compactMap { $0 }.map {
        PromptItem(
          promptId: "queued", text: $0, origin: .human, status: .queued,
          queuedAt: "2026-12-24T00:00:00Z")
      }
      var pane = try #require(client.pane(paneId))
      // Not a time, so the notice has no clock and two drawings are the same.
      pane.agent?.silentSince = silent ? "unknown" : nil
      client.upsertPane(pane)
      let view = AgentConversationView(
        client: client, paneId: paneId, showsConfiguration: false,
        style: .pane(SoyehtThemeColorSet(palette: AgentColumnBench.palette)))
      return try #require(
        PaneInteriorRendering.bitmap(view, size: CGSize(width: Self.width, height: height)))
    }

    /// How many pixels two drawings of the same size do not share.
    private func difference(_ one: NSBitmapImageRep, _ two: NSBitmapImageRep) throws -> Int {
      let a = try #require(one.bitmapData)
      let b = try #require(two.bitmapData)
      let step = one.bitsPerPixel / 8
      var count = 0
      for y in 0..<one.pixelsHigh {
        for x in 0..<one.pixelsWide {
          let at = y * one.bytesPerRow + x * step
          if (0..<3).contains(where: { abs(Int(a[at + $0]) - Int(b[at + $0])) > 24 }) { count += 1 }
        }
      }
      return count
    }

    /// How much of the sent message's text shows: 1 is all of it, 0 none. It is what changes in
    /// the drawing when the text does, against the same in a pane with room for everything.
    private func shown(height: CGFloat, queued: String? = nil) throws -> Double {
      let whole = try difference(
        picture(height: 900, queued: queued),
        picture(sent: Self.other, height: 900, queued: queued))
      try #require(whole > 100, "the text is drawn where there is room")
      let here = try difference(
        picture(height: height, queued: queued),
        picture(sent: Self.other, height: height, queued: queued))
      return Double(here) / Double(whole)
    }

    @Test func twoDrawingsOfTheSamePaneAreTheSame() throws {
      #expect(try difference(picture(height: 264), picture(height: 264)) == 0)
    }

    /// 264 is the pane where it was seen: an avatar's, in half the height of a window.
    @Test(arguments: [217, 240, 264, 290, 330, 400] as [CGFloat])
    func theSentMessageShowsWhileTheAgentIsSilent(height: CGFloat) throws {
      let shown = try shown(height: height)
      #expect(shown > 0.9, "\(shown) of the message shows in a conversation of \(height)")
    }

    @Test func theSentMessageAndTheWaitingOneBothShowWhileTheAgentIsSilent() throws {
      let shown = try shown(height: 264, queued: "then run the tests")
      #expect(shown > 0.9, "\(shown) of the message shows")
      let waiting = try difference(
        picture(height: 264, queued: "then run the tests"),
        picture(height: 264, queued: "and open a new file"))
      #expect(waiting > 100, "the message that waits shows")
    }

    /// A request keeps the room it had: what asks for an answer comes before what is only read.
    @Test func aRequestTakesTheRoomItNeedsBeforeTheTranscript() {
      let layout = AgentConversationLayout()
      #expect(layout.split(room: 150, waiting: 200) == .init(transcript: 0, waiting: 150))
      #expect(layout.split(room: 150, waiting: 100) == .init(transcript: 50, waiting: 100))
      #expect(
        layout.split(room: 10, waiting: 200)
          == .init(transcript: 0, waiting: AgentConversationLayout.waitingMinimum))
    }

    @Test func theTranscriptKeepsAMessagesRoomFromWhatIsOnlyRead() {
      let message = AgentConversationLayout.messageRoom
      let minimum = AgentConversationLayout.waitingMinimum
      let queue = AgentConversationLayout(transcriptKeeps: message)
      #expect(queue.split(room: 400, waiting: 128) == .init(transcript: 272, waiting: 128))
      #expect(
        queue.split(room: message + 100, waiting: 128) == .init(transcript: message, waiting: 100))
      #expect(
        queue.split(room: message + 10, waiting: 128)
          == .init(transcript: message + 10 - minimum, waiting: minimum))
      // The notice alone is given up whole where only a cut piece of it would fit.
      let notice = AgentConversationLayout(transcriptKeeps: message, waitingGivesWay: true)
      #expect(
        notice.split(room: message + minimum, waiting: 128)
          == .init(transcript: message, waiting: minimum))
      #expect(
        notice.split(room: message + minimum - 1, waiting: 128)
          == .init(transcript: message + minimum - 1, waiting: 0))
      #expect(notice.split(room: 20, waiting: 0) == .init(transcript: 20, waiting: 0))
    }
  }
#endif
