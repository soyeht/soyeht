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

    /// A drawing of the conversation. Each is made once, and the main actor, which every other test
    /// shares, is given back before each: a drawing holds it.
    private func picture(
      sent: String = Self.sent, height: CGFloat, silent: Bool = true, queued: String? = nil,
      state: PaneState = .working, again: Bool = false
    ) async throws -> NSBitmapImageRep {
      let key = "\(sent) \(height) \(silent) \(queued ?? "") \(state)"
      if let known = Self.drawn[key], !again { return known }
      await Task.yield()
      let drawn = try #require(
        PaneInteriorRendering.bitmap(
          conversation(sent: sent, silent: silent, queued: queued, state: state),
          size: CGSize(width: Self.width, height: height), turns: 2))
      Self.drawn[key] = drawn
      return drawn
    }
    private static var drawn: [String: NSBitmapImageRep] = [:]

    /// The conversation where there is room for everything.
    private static let roomy: CGFloat = 480

    /// How many pixels two drawings of the same size do not share. Rows that are the same are
    /// passed over whole. The margin at the trailing edge is left out: the scroll bar flashes there.
    private func difference(_ one: NSBitmapImageRep, _ two: NSBitmapImageRep) throws -> Int {
      let a = try #require(one.bitmapData)
      let b = try #require(two.bitmapData)
      let step = one.bitsPerPixel / 8
      let rowBytes = one.bytesPerRow
      let edge = Int((one.size.width - PaneInteriorMetrics.cardPadding) * 2)
      var count = 0
      for y in 0..<one.pixelsHigh where memcmp(a + y * rowBytes, b + y * rowBytes, rowBytes) != 0 {
        for x in 0..<edge {
          let at = y * rowBytes + x * step
          if abs(Int(a[at]) - Int(b[at])) > 24 || abs(Int(a[at + 1]) - Int(b[at + 1])) > 24
            || abs(Int(a[at + 2]) - Int(b[at + 2])) > 24
          {
            count += 1
          }
        }
      }
      return count
    }

    /// How much of the sent message's text shows in `drawn`: 1 is all of it, 0 none. It is what
    /// changes in the drawing when the text does, against the same where there is room.
    private func shown(in drawn: NSBitmapImageRep, queued: String? = nil) async throws -> Double {
      let whole = try difference(
        await picture(height: Self.roomy), await picture(sent: Self.other, height: Self.roomy))
      try #require(whole > 100, "the text is drawn where there is room")
      let here = try difference(
        drawn, await picture(sent: Self.other, height: drawn.size.height, queued: queued))
      return Double(here) / Double(whole)
    }

    enum Notice { case whole, row, gone, cut }

    private func blocks(_ color: (Int, Int, Int), in drawn: NSBitmapImageRep) -> [CGRect] {
      PaneContentMeasure.blocks(
        in: drawn, color: color, minimum: CGSize(width: 24, height: 4))
    }

    /// The form the notice has in `drawn`. The card is known by the button inside it, and compared
    /// with itself where there is room.
    private func notice(in drawn: NSBitmapImageRep) async throws -> Notice {
      let roomy = try await picture(height: Self.roomy)
      let wholeButton = try #require(blocks(Self.button, in: roomy).first)
      let wholeCard = try #require(
        blocks(Self.card, in: roomy).first { $0.contains(wholeButton) })
      guard let button = blocks(Self.button, in: drawn).first else { return .gone }
      guard abs(button.height - wholeButton.height) < 1 else { return .cut }
      guard let card = blocks(Self.card, in: drawn).first(where: { $0.contains(button) }) else {
        return .row
      }
      return abs(card.height - wholeCard.height) < 1 ? .whole : .cut
    }

    @Test func twoDrawingsOfTheSamePaneAreTheSame() async throws {
      let first = try await picture(height: 264)
      let second = try await picture(height: 264, again: true)
      #expect(try difference(first, second) == 0)
    }

    /// Six heights; 264 is the pane where it was seen, an avatar's in half the height of a window.
    /// The message shows at each, and the notice goes from the card to one row before it is dropped,
    /// and is never cut.
    @Test(
      arguments: zip(
        [217, 240, 264, 290, 330, 400] as [CGFloat],
        [Notice.gone, .row, .row, .row, .whole, .whole]))
    func theSentMessageShowsAndTheNoticeIsNeverCut(
      height: CGFloat, form: Notice
    ) async throws {
      let drawn = try await picture(height: height)
      let shown = try await shown(in: drawn)
      #expect(shown > 0.9, "\(shown) of the message shows in a conversation of \(height)")
      let found = try await notice(in: drawn)
      #expect(found == form)
      if form == .gone {
        let bare = try await picture(height: height, silent: false)
        #expect(try difference(drawn, bare) == 0)
      }
    }

    /// With no stop control in the composer the notice holds the only one: it is not dropped.
    @Test func theNoticeStaysWhereTheComposerCannotStopTheTurn() async throws {
      let found = try await notice(in: picture(height: 217, state: .idle))
      #expect(found == .row)
    }

    @Test func theSentMessageAndTheWaitingOneBothShowWhileTheAgentIsSilent() async throws {
      let drawn = try await picture(height: 290, queued: "then run the tests")
      let shown = try await shown(in: drawn, queued: "then run the tests")
      #expect(shown > 0.9, "\(shown) of the message shows")
      let other = try await picture(height: 290, queued: "and open a new file")
      let waiting = try difference(drawn, other)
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
