#if os(macOS)
  import AppKit
  import SoyehtProtocol
  import SwiftUI
  import Testing

  @testable import SoyehtClient
  @testable import SoyehtTheme

  /// In a pane too short for everything, the notice that nothing has arrived yet put the message it
  /// is about out of sight. These tests draw the real conversation at several heights and read
  /// from the picture whether the message is there, and that the notice is whole, in one row or
  /// gone, and never cut.
  @MainActor @Suite struct AgentConversationRoomTests {
    private static let width: CGFloat = 420
    private static let sent = "reply with three short sentences"
    private static let other = "count every file in this folder"
    /// 264 is the pane where it was seen: an avatar's, in half the height of a window.
    nonisolated private static let heights: [CGFloat] = [217, 240, 264, 290, 330, 400]
    /// The fills of the cards and of the "Cancel turn" button, as no other part has them.
    private static let card = (0, 0, 255)
    private static let button = (0, 255, 0)
    private static let style: AgentConversationStyle = {
      let pane = AgentConversationStyle.pane(
        SoyehtThemeColorSet(palette: AgentColumnBench.palette))
      return AgentConversationStyle(
        canvas: Color(red: 0, green: 0, blue: 1), face: pane.face,
        well: Color(red: 0, green: 1, blue: 0), border: pane.border, ink: pane.ink,
        secondary: pane.secondary, muted: pane.muted, accent: pane.accent, success: pane.success,
        warning: pane.warning, danger: pane.danger, bodyFont: pane.bodyFont,
        captionFont: pane.captionFont, controlFont: pane.controlFont,
        headingFont: pane.headingFont, monoFont: pane.monoFont, monoSmallFont: pane.monoSmallFont,
        canonicalLayout: pane.canonicalLayout)
    }()

    /// The conversation after a long reply and one sent message, `height` tall.
    private func conversation(
      sent: String = Self.sent, silent: Bool = true, queued: String? = nil, asks: Bool = false,
      state: PaneState = .working
    ) throws -> some View {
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
      pane.state = state
      // Not a time, so the notice has no clock and two drawings are the same.
      pane.agent?.silentSince = silent ? "unknown" : nil
      client.upsertPane(pane)
      return AgentConversationView(
        client: client, paneId: paneId, showsConfiguration: false, style: Self.style)
    }

    private func size(_ height: CGFloat) -> CGSize { CGSize(width: Self.width, height: height) }

    private func picture(
      sent: String = Self.sent, height: CGFloat, silent: Bool = true, queued: String? = nil
    ) throws -> NSBitmapImageRep {
      try #require(
        PaneInteriorRendering.bitmap(
          conversation(sent: sent, silent: silent, queued: queued), size: size(height)))
    }

    private enum Notice: Equatable { case whole, row, gone, cut }

    /// The form the notice has in `view`. The card is known by the button inside it, and compared
    /// with itself in a pane that has room for everything.
    private func notice(in view: some View, height: CGFloat) throws -> Notice {
      func blocks(_ height: CGFloat, _ color: (Int, Int, Int)) -> [CGRect] {
        PaneContentMeasure.blocks(
          of: view, size: size(height), color: color, minimum: CGSize(width: 24, height: 4))
      }
      func card(_ height: CGFloat, holding button: CGRect) -> CGRect? {
        blocks(height, Self.card).first { $0.contains(button) }
      }
      let wholeButton = try #require(blocks(900, Self.button).first)
      let wholeCard = try #require(card(900, holding: wholeButton))
      guard let button = blocks(height, Self.button).first else { return .gone }
      guard abs(button.height - wholeButton.height) < 1 else { return .cut }
      guard let card = card(height, holding: button) else { return .row }
      return abs(card.height - wholeCard.height) < 1 ? .whole : .cut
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

    @Test(arguments: heights)
    func theSentMessageShowsWhileTheAgentIsSilent(height: CGFloat) throws {
      let shown = try shown(height: height)
      #expect(shown > 0.9, "\(shown) of the message shows in a conversation of \(height)")
    }

    @Test func theNoticeGoesToOneRowBeforeItIsDroppedAndIsNeverCut() throws {
      let forms = try Self.heights.map { try notice(in: conversation(), height: $0) }
      #expect(forms == [.gone, .row, .row, .row, .whole, .whole])
      // Dropped, it leaves nothing behind.
      let bare = try difference(picture(height: 217), picture(height: 217, silent: false))
      #expect(bare == 0)
    }

    /// With no stop control in the composer the notice holds the only one, at any height.
    @Test func theNoticeStaysWhereTheComposerCannotStopTheTurn() throws {
      for height in Self.heights {
        let form = try notice(in: conversation(state: .idle), height: height)
        #expect(form == .row || form == .whole, "\(form) at \(height)")
      }
    }

    @Test func theSentMessageAndTheWaitingOneBothShowWhileTheAgentIsSilent() throws {
      let shown = try shown(height: 290, queued: "then run the tests")
      #expect(shown > 0.9, "\(shown) of the message shows")
      let waiting = try difference(
        picture(height: 290, queued: "then run the tests"),
        picture(height: 290, queued: "and open a new file"))
      #expect(waiting > 100, "the message that waits shows")
    }

    private func heights(
      _ layout: AgentConversationLayout, room: CGFloat, notice: Bool = true, waiting: CGFloat = 0
    ) -> [CGFloat] {
      let given = layout.heights(
        room: room, notice: notice ? (whole: 128, row: 41) : (whole: 0, row: 0), waiting: waiting)
      #expect(given.transcript + given.notice + given.waiting == max(room, given.waiting))
      return [given.transcript, given.notice, given.waiting]
    }

    @Test func theRoomIsDividedInTheOrderTheRuleSays() {
      let silent = AgentConversationLayout(messageRoom: 77, asksForAnswer: false)
      #expect(heights(silent, room: 205) == [77, 128, 0])
      #expect(heights(silent, room: 204) == [163, 41, 0])
      #expect(heights(silent, room: 118) == [77, 41, 0])
      #expect(heights(silent, room: 117) == [117, 0, 0])
      // What waits to be sent comes before the notice, and scrolls in the room it has.
      #expect(heights(silent, room: 300, waiting: 82) == [90, 128, 82])
      #expect(heights(silent, room: 260, waiting: 82) == [137, 41, 82])
      #expect(heights(silent, room: 150, waiting: 200) == [77, 0, 73])
      let minimum = AgentConversationLayout.waitingMinimum
      #expect(heights(silent, room: 100, waiting: 200) == [100 - minimum, 0, minimum])
      let only = AgentConversationLayout(
        messageRoom: 77, asksForAnswer: false, noticeStays: true)
      #expect(heights(only, room: 60) == [19, 41, 0])
    }

    /// A request keeps the room it had: what asks for an answer comes before what is only read.
    @Test func aRequestTakesTheRoomItNeedsFirst() {
      let asks = AgentConversationLayout(messageRoom: 77)
      let minimum = AgentConversationLayout.waitingMinimum
      #expect(heights(asks, room: 150, waiting: 200) == [0, 0, 150])
      #expect(heights(asks, room: 150, waiting: 100) == [50, 0, 100])
      #expect(heights(asks, room: 10, notice: false, waiting: 200) == [0, 0, minimum])
    }
  }
#endif
