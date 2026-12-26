#if os(macOS)
  import SoyehtProtocol
  import SwiftUI
  import Testing

  @testable import SoyehtClient
  @testable import SoyehtTheme
  @testable import SoyehtVoice

  /// The floor of a pane kind is what the layout believes the pane needs; the view is what it
  /// asks for. When the view asks for more than its floor, the layout gives it a slot too small
  /// and the pane draws past it. These tests lay the real view out at its floor, in the states
  /// that change what it asks for, and read where its parts are: the composer's send button and
  /// a request's buttons must be inside the pane and whole, not merely "needed no more than the
  /// floor".
  ///
  /// The agent pane is the one kind whose body is a shared view, so it is measured here; the
  /// other kinds' bodies belong to the Mac program, which no package test can lay out. For those
  /// the guard is `PaneShell`'s slot (`PaneShellSlotTests`): whatever their body asks for, the
  /// card keeps the size of its slot.
  @MainActor enum AgentColumnBench {
    static let paneWidth = PaneLayoutFixture.floors[.agent]?.width ?? 0
    /// The body of the agent pane at its floor: what the floor leaves under the header.
    static var floorBodyHeight: Double {
      let floor = PaneLayoutFixture.floors[.agent]?.height ?? 0
      return floor - 2 * PaneLayoutContentMetrics.paneCardInset
        - PaneLayoutContentMetrics.genericPaneHeaderHeight
        - PaneLayoutContentMetrics.paneStackSpacing
    }
    static var bodyWidth: Double {
      paneWidth - 2 * PaneLayoutContentMetrics.paneCardInset
    }
    /// Typed, so the send button is enabled and drawn in full.
    nonisolated static let shortDraft = "hello"
    nonisolated static let longDraft = (1...20).map { "line \($0)" }.joined(separator: "\n")

    /// One state of the pane: which rows it has, and what is typed.
    struct State: CustomStringConvertible {
      var avatar = false
      var taskRow = false
      var banner = false
      var permission = false
      var draft = AgentColumnBench.shortDraft
      /// Prompts waiting in the queue, and whether a web element waits to be sent.
      var queued = 0
      var webDraft = false

      var description: String {
        "avatar \(avatar), task row \(taskRow), banner \(banner), request \(permission), "
          + "draft of \(draft.split(separator: "\n").count) lines, queued \(queued), "
          + "web draft \(webDraft)"
      }

      /// Every combination of the rows and of a short and a long draft.
      static var all: [State] {
        var states: [State] = []
        for bits in 0..<32 {
          states.append(
            State(
              avatar: bits & 1 != 0, taskRow: bits & 2 != 0, banner: bits & 4 != 0,
              permission: bits & 8 != 0,
              draft: bits & 16 != 0 ? AgentColumnBench.longDraft : AgentColumnBench.shortDraft))
        }
        // Things waiting under the transcript, with and without a request: they must not push
        // a request's buttons out of the scrolled rows.
        for (queued, webDraft) in [(2, false), (4, false), (8, false), (0, true), (4, true)] {
          for permission in [false, true] {
            for rows in [false, true] {
              for draft in [AgentColumnBench.shortDraft, AgentColumnBench.longDraft] {
                states.append(
                  State(
                    avatar: rows, taskRow: rows, banner: rows, permission: permission,
                    draft: draft, queued: queued, webDraft: webDraft))
              }
            }
          }
        }
        return states
      }
    }

    /// The palette of the app with an ink no other part of the pane uses: the send button and the
    /// request's primary button are filled with it, so they are found by it in a rendering.
    static let inkColor = (255, 0, 255)
    static var palette: SoyehtThemePalette { palette(marking: .ink) }

    /// The color of the palette that a rendering is searched for.
    enum Marked { case ink, warning }

    static func palette(marking marked: Marked) -> SoyehtThemePalette {
      let p = SoyehtThemeColors.palette
      var ansi = p.ansi
      if marked == .warning { ansi[3] = "#FF00FF" }
      return SoyehtThemePalette(
        screen: p.screen, canvas: p.canvas, face: p.face, hover: p.hover, well: p.well,
        window: p.window, ink: marked == .ink ? "#FF00FF" : p.ink, secondary: p.secondary,
        muted: p.muted, accent: p.accent,
        onAccent: p.onAccent, shadowDark: p.shadowDark, shadowLight: p.shadowLight,
        wellShadow: p.wellShadow, wellRim: p.wellRim, track: p.track, cast: p.cast,
        wellLip: p.wellLip,
        selection: p.selection, agentPlates: p.agentPlates, ansi: ansi,
        syntaxType: p.syntaxType, diffAdded: p.diffAdded,
        presentationLetterbox: p.presentationLetterbox)
    }

    static func session(_ recognizer: LoopFakeRecognizer = LoopFakeRecognizer())
      -> AvatarPaneSession
    {
      AvatarPaneSession(
        paneId: "p", workspaceId: "w", avatarId: "a1", host: AvatarPaneFakeHost(), stage: nil,
        preferences: scratchDefaults("pane-content-floor"),
        makeLoop: {
          VoiceLoopController(
            audio: FakeAudio(), recognizer: { recognizer }, synthesizer: FakeVoice(),
            activity: ScriptedActivity())
        })
    }

    /// The real column in `state`, with stand-ins of the Mac's task row and banner at the
    /// heights the Mac draws them.
    static func column(_ state: State, session: AvatarPaneSession, marking marked: Marked = .ink)
      -> some View
    {
      let client = PaneInteriorFixture.client()
      if !state.permission { client.agentPanes[PaneInteriorFixture.paneId]?.permission = nil }
      client.agentPanes[PaneInteriorFixture.paneId]?.queue = (0..<state.queued).map { index in
        PromptItem(
          promptId: "queued-\(index)", text: "Run the tests again after the change \(index)",
          origin: .human, status: .queued, queuedAt: "2026-12-15T00:00:00Z")
      }
      if state.webDraft {
        client.agentWebDrafts[PaneInteriorFixture.paneId] = AgentWebAttachmentDraft(
          sourcePaneId: "web",
          package: WebElementPackage(
            url: "https://example.test/", title: "Example",
            elements: [
              pickedElement(
                selector: "button",
                image: AttachmentRef(
                  attachmentId: "10000000-0000-0000-0000-000000000000", mimeType: "image/png",
                  name: "element.png", bytes: "1"))
            ]),
          images: [])
      }
      AgentPromptDrafts.shared.set(state.draft, for: PaneInteriorFixture.paneId)
      let style = AgentConversationStyle.pane(
        SoyehtThemeColorSet(palette: palette(marking: marked)))
      return AgentPaneColumn(
        client: client, pane: client.pane(PaneInteriorFixture.paneId)!, isVisible: true,
        style: style, avatar: state.avatar ? session : nil, openAvatarSettings: {},
        conversationMinimumWidth: CGFloat(paneWidth - 2 * PaneLayoutContentMetrics.paneCardInset),
        task: {
          if state.taskRow {
            Color.clear.frame(height: PaneLayoutContentMetrics.agentTaskHeight)
              .accessibilityIdentifier("task-row")
          }
        },
        banner: {
          if state.banner {
            Text("The agent ended")
              .frame(maxWidth: .infinity, alignment: .leading)
              .padding(.horizontal, PaneInteriorMetrics.cardPadding)
              .padding(.vertical, PaneLayoutContentMetrics.terminalStateVerticalInset)
              .accessibilityIdentifier("banner")
          }
        },
        stage: { session in
          AvatarPaneStage(session: session, style: style, background: .clear, docked: true)
        },
        harnessControl: { Text("Codex") })
    }

    /// How much of `color` a rendering of `view` has: the sum, over its pixels, of how near each is
    /// to the colour. Words that wrap have the ink they have in one line, and words cut have less.
    static func ink(of view: some View, size: CGSize, color: Color) throws -> Double {
      let bitmap = try #require(PaneInteriorRendering.bitmap(view, size: size, turns: 2))
      let data = try #require(bitmap.bitmapData)
      let rgb = try #require(NSColor(color).usingColorSpace(.sRGB))
      let wanted = [rgb.redComponent, rgb.greenComponent, rgb.blueComponent].map { Int($0 * 255) }
      let step = bitmap.bitsPerPixel / 8
      var sum = 0.0
      for y in 0..<bitmap.pixelsHigh {
        let row = data + y * bitmap.bytesPerRow
        for x in 0..<bitmap.pixelsWide {
          let pixel = row + x * step
          let away = max(
            abs(Int(pixel[0]) - wanted[0]), abs(Int(pixel[1]) - wanted[1]),
            abs(Int(pixel[2]) - wanted[2]), 255 - Int(pixel[3]))
          if away < 64 { sum += 1 - Double(away) / 255 }
        }
      }
      return sum
    }

    /// The buttons filled with the ink (the send button, a request's primary button) when the
    /// body is `height` tall.
    static func buttons(_ state: State, body height: Double, session: AvatarPaneSession)
      -> [CGRect]
    {
      defer { AgentPromptDrafts.shared.set("", for: PaneInteriorFixture.paneId) }
      return PaneContentMeasure.blocks(
        of: column(state, session: session),
        size: CGSize(width: bodyWidth, height: height), color: inkColor,
        minimum: CGSize(width: 24, height: 16))
    }

    /// The buttons a pane in `state` has when it has all the room it likes: what the pane at its
    /// floor must still show, whole.
    static func wholeButtons(_ state: State, session: AvatarPaneSession) -> [CGRect] {
      var tall = state
      (tall.avatar, tall.taskRow, tall.banner) = (false, false, false)
      // The rows are off, so states that differ only in them have the same reference: it is
      // drawn once for each of the others (a drawing is half a second of the main actor).
      let key = tall.description
      if let known = wholeButtonsKnown[key] { return known }
      let drawn = buttons(tall, body: 900, session: session)
      wholeButtonsKnown[key] = drawn
      return drawn
    }
    private static var wholeButtonsKnown: [String: [CGRect]] = [:]

    /// Whether every button of `reference` is in `rects`, inside `body`, at its own size: a
    /// button cut by a clip or a scroll view is found smaller.
    static func containsAll(_ reference: [CGRect], in rects: [CGRect], body: CGSize) -> Bool {
      let inside = rects.filter {
        CGRect(origin: .zero, size: body).insetBy(dx: -1, dy: -1).contains($0)
      }
      return reference.allSatisfy { wanted in
        inside.contains {
          abs($0.width - wanted.width) < 2 && abs($0.height - wanted.height) < 2
        }
      }
    }
  }

  /// At the floor of the agent pane, in every state the rows can be in, the person can still
  /// send what they typed and answer a request that waits. Rows give way for that
  /// (`AgentPaneFit`), and the test reads where the buttons are on screen.
  @MainActor @Test(arguments: AgentColumnBench.State.all)
  func anAgentPaneAtItsFloorShowsTheComposerAndTheButtonsOfARequest(
    state: AgentColumnBench.State
  ) {
    let session = AgentColumnBench.session()
    let body = CGSize(
      width: AgentColumnBench.bodyWidth, height: AgentColumnBench.floorBodyHeight)
    let wanted = AgentColumnBench.wholeButtons(state, session: session)
    // The send button, and the request's primary button when there is a request.
    #expect(wanted.count == (state.permission ? 2 : 1), "reference buttons: \(wanted)")
    let found = AgentColumnBench.buttons(state, body: body.height, session: session)
    #expect(
      AgentColumnBench.containsAll(wanted, in: found, body: body),
      "a button is cut or outside the pane: \(state); wanted \(wanted), found \(found)")
  }

  /// The same at every height from the floor up, for the richest pane: the avatar, the task row
  /// and the banner, with a request, a long draft and four prompts queued.
  @MainActor @Test func theButtonsStayInsideAtEveryBodyHeightFromTheFloorUp() {
    let session = AgentColumnBench.session()
    let state = AgentColumnBench.State(
      avatar: true, taskRow: true, banner: true, permission: true,
      draft: AgentColumnBench.longDraft, queued: 4)
    let wanted = AgentColumnBench.wholeButtons(state, session: session)
    var height = AgentColumnBench.floorBodyHeight
    while height <= 800 {
      let body = CGSize(width: AgentColumnBench.bodyWidth, height: height)
      let found = AgentColumnBench.buttons(state, body: height, session: session)
      #expect(
        AgentColumnBench.containsAll(wanted, in: found, body: body),
        "a button is cut or outside a body of \(height): found \(found)")
      height += 37
    }
  }

  /// Why a conversation did not start is a sentence the person has to read whole. All its ink is in
  /// the pane at the floor and in the panes above it, wherever the avatar is, and at the floor the
  /// composer's send button is still whole.
  @MainActor
  @Test(arguments: [(0.0, 0.0), (110, 300), (400, 300)])
  func theNoticeOfARefusedConversationIsWholeInThePane(wider: Double, taller: Double)
    async throws
  {
    let recognizer = LoopFakeRecognizer()
    recognizer.authorization = .denied(.microphone)
    let session = AgentColumnBench.session(recognizer)
    session.toggleVoice()
    try await waitUntil { session.notice != nil }
    let body = CGSize(
      width: AgentColumnBench.bodyWidth + wider, height: AgentColumnBench.floorBodyHeight + taller)
    let state = AgentColumnBench.State(avatar: true)
    // The theme's own warning color is near other parts of the pane on some Macs.
    let style = AgentConversationStyle.pane(
      SoyehtThemeColorSet(palette: AgentColumnBench.palette(marking: .warning)))
    func ink(_ view: some View, _ size: CGSize) throws -> Double {
      try AgentColumnBench.ink(of: view, size: size, color: style.warning)
    }
    let whole = try ink(
      Text(refusedMicrophone).font(style.captionFont).foregroundStyle(style.warning).fixedSize(),
      CGSize(width: 900, height: 40))
    let shown = try ink(
      AgentColumnBench.column(state, session: session, marking: .warning), body)
    #expect(whole > 0 && abs(shown / whole - 1) < 0.05, "\(shown) of \(whole) in \(body)")
    // Each drawing holds the main actor of the whole suite: the button is looked for once.
    guard wider == 0, taller == 0 else { return }
    #expect(
      AgentColumnBench.containsAll(
        AgentColumnBench.wholeButtons(state, session: session),
        in: AgentColumnBench.buttons(state, body: body.height, session: session),
        body: CGSize(width: AgentColumnBench.bodyWidth, height: body.height)))
  }

  /// The record of a session that moved away shows its card whole, with the button that brings the
  /// session back, from the floor up and also under it: the avatar, the task row and then the
  /// conversation give way (`AgentPaneFit`). The card's stand-in is as tall as the Mac draws it with a
  /// note of two lines, and it is filled with the ink so it is found in the rendering.
  @MainActor @Test func theCardOfARecordIsWholeAtEveryBodyHeight() throws {
    let card = CGSize(width: 200, height: 130)
    let client = PaneInteriorFixture.client()
    client.agentPanes[PaneInteriorFixture.paneId]?.permission = nil
    var pane = try #require(client.pane(PaneInteriorFixture.paneId))
    pane.move = PaneMove(
      moveId: "m", state: .committed, peer: MovePeer(engineId: "e2", name: "Linux box"))
    client.acceptPane(pane)
    let session = AgentColumnBench.session()
    let style = AgentConversationStyle.pane(SoyehtThemeColorSet(palette: AgentColumnBench.palette))
    let ink = AgentColumnBench.inkColor
    let column = AgentPaneColumn(
      client: client, pane: pane, isVisible: true, style: style, avatar: session,
      openAvatarSettings: {},
      conversationMinimumWidth: CGFloat(AgentColumnBench.bodyWidth),
      task: { Color.clear.frame(height: PaneLayoutContentMetrics.agentTaskHeight) },
      banner: {
        Color(red: Double(ink.0) / 255, green: Double(ink.1) / 255, blue: Double(ink.2) / 255)
          .frame(width: card.width, height: card.height)
      },
      stage: { AvatarPaneStage(session: $0, style: style, background: .clear, docked: true) },
      harnessControl: { Text("Codex") })
    for height in [150, 200, AgentColumnBench.floorBodyHeight, 400, 700] {
      let body = CGSize(width: AgentColumnBench.bodyWidth, height: height)
      let found = PaneContentMeasure.blocks(of: column, size: body, color: ink, minimum: card)
      #expect(found.map(\.size) == [card], "a body of \(height): \(found)")
    }
  }

  /// Where the layout puts the avatar's square (red), its line and buttons (green) and the
  /// conversation (blue), read from a rendering of the real layout.
  @MainActor @Suite struct AvatarDockLayoutTests {
    /// The avatar's line and buttons when the line wraps: the same area at every width.
    private struct Wrapping: Layout {
      let area: CGFloat

      func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let width = proposal.width ?? DesignTokens.Layout.avatarDockSide
        return CGSize(width: width, height: width > 0 ? area / width : 0)
      }

      func placeSubviews(
        in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
      ) {
        for view in subviews {
          view.place(at: bounds.origin, proposal: ProposedViewSize(bounds.size))
        }
      }
    }

    private func rects(
      body: CGSize, taskAndBanner: Bool = false, conversationMinimum: CGFloat = 0,
      controlsArea: CGFloat? = nil
    ) -> (stage: CGRect?, controls: CGRect?, conversation: CGRect?) {
      let green = Color(red: 0, green: 1, blue: 0)
      let view = AgentPaneLayout(hasAvatar: true, conversationMinimumWidth: 300) {
        if taskAndBanner {
          Color(red: 0, green: 1, blue: 1).frame(height: 34)
            .layoutValue(key: AgentPaneSlotKey.self, value: .task)
          Color(red: 1, green: 1, blue: 0).frame(height: 40)
            .layoutValue(key: AgentPaneSlotKey.self, value: .banner)
        }
        Color(red: 1, green: 0, blue: 0).layoutValue(key: AgentPaneSlotKey.self, value: .stage)
        Group {
          if let controlsArea {
            Wrapping(area: controlsArea) { green }
          } else {
            green.frame(height: 40)
          }
        }
        .layoutValue(key: AgentPaneSlotKey.self, value: .controls)
        Color(red: 0, green: 0, blue: 1).frame(minHeight: conversationMinimum).layoutValue(
          key: AgentPaneSlotKey.self, value: .conversation)
      }
      .frame(width: body.width, height: body.height)
      func block(_ color: (Int, Int, Int)) -> CGRect? {
        PaneContentMeasure.blocks(
          of: view, size: body, color: color, minimum: CGSize(width: 8, height: 8)
        )
        .first
      }
      return (block((255, 0, 0)), block((0, 255, 0)), block((0, 0, 255)))
    }

    /// A notice wraps in the width the avatar has, and the avatar gives way until the notice and
    /// the buttons under it are whole: at the left, above, and beside the smallest avatar.
    @Test func whatStandsWithTheAvatarIsWholeWhereItsLineWraps() throws {
      // Beside the smallest avatar the area is larger, so that the line is taller than the avatar
      // and the gap under it.
      enum Place { case left, above, beside }
      let sizes: [(Int, Int, area: CGFloat, place: Place)] = [
        (1000, 500, 16_000, .left), (700, 300, 16_000, .left), (340, 800, 16_000, .above),
        (340, 500, 16_000, .above), (340, 300, 32_000, .beside),
      ]
      for (width, height, area, place) in sizes {
        let found = rects(body: CGSize(width: width, height: height), controlsArea: area)
        let controls = try #require(found.controls, "\(width) by \(height)")
        #expect(
          abs(controls.height - area / controls.width) < 2, "\(controls) in \(width) by \(height)")
        let stage = try #require(found.stage)
        let conversation = try #require(found.conversation)
        let lands: Place =
          controls.minX >= stage.maxX - 1
          ? .beside : (conversation.minX >= stage.maxX - 1 ? .left : .above)
        #expect(lands == place, "\(width) by \(height)")
      }
    }

    @Test func aWidePaneHasTheAvatarAtTheLeftOfTheConversation() throws {
      let found = rects(body: CGSize(width: 1000, height: 500))
      let stage = try #require(found.stage)
      let conversation = try #require(found.conversation)
      #expect(abs(stage.width - DesignTokens.Layout.avatarDockSide) < 2)
      #expect(abs(stage.height - stage.width) < 2, "a square")
      #expect(conversation.minX >= stage.maxX - 1, "the conversation is beside it")
      let controls = try #require(found.controls)
      #expect(controls.minY >= stage.maxY - 1 && abs(controls.midX - stage.midX) < 2)
    }

    @Test func aPaneWithATaskRowAndABannerKeepsTheAvatarAsTheSmallestBeforeGivingItUp() throws {
      // The avatar fits above the conversation at 107 points, but not with the two rows above
      // it: it shrinks to the smallest, which fits.
      let found = rects(
        body: CGSize(width: 340, height: 380), taskAndBanner: true, conversationMinimum: 150)
      let stage = try #require(found.stage)
      #expect(abs(stage.width - DesignTokens.Layout.avatarStageCollapsedHeight) < 2)
      // Every height down to where even the smallest does not fit has an avatar.
      for height in stride(from: 380.0, through: 340.0, by: -4.0) {
        let shown = rects(
          body: CGSize(width: 340, height: height), taskAndBanner: true, conversationMinimum: 150)
        #expect(shown.stage != nil, "height \(height)")
      }
    }

    @Test func theDockedSquareIsRoundedWhateverItsBackground() throws {
      let session = AgentColumnBench.session()
      let style = AgentConversationStyle.pane(
        SoyehtThemeColorSet(palette: AgentColumnBench.palette))
      let view = AvatarPaneStage(
        session: session, style: style, background: Color(red: 1, green: 0, blue: 0), docked: true)
      let bitmap = try #require(
        PaneInteriorRendering.bitmap(view, size: CGSize(width: 200, height: 200)))
      func isRed(_ x: Int, _ y: Int) -> Bool {
        guard let color = bitmap.colorAt(x: x, y: y) else { return false }
        return color.redComponent > 0.9 && color.greenComponent < 0.1 && color.alphaComponent > 0.9
      }
      #expect(isRed(200, 60), "the square is filled")
      #expect(!isRed(1, 1), "its corner is cut, not a sharp square")
      #expect(!isRed(398, 398))
    }

    @Test func aNarrowTallPaneHasTheAvatarAboveTheConversation() throws {
      let found = rects(body: CGSize(width: 340, height: 800))
      let stage = try #require(found.stage)
      let conversation = try #require(found.conversation)
      #expect(abs(stage.midX - 170) < 2, "centred")
      #expect(conversation.minY >= stage.maxY - 1, "the conversation is under it")
      #expect(conversation.width > 300)
    }
  }

  /// The rule that says what gives way, on plain heights.
  @Suite struct AgentPaneFitTests {
    private let spacing: CGFloat = 12

    private func rows(task: Bool = true, banner: Bool = true, avatar: Bool = true)
      -> [AgentPaneRow]
    {
      [
        AgentPaneRow(slot: .task, ideal: task ? 34 : 0, minimum: task ? 34 : 0),
        AgentPaneRow(slot: .banner, ideal: banner ? 40 : 0, minimum: banner ? 40 : 0),
        AgentPaneRow(slot: .stage, ideal: avatar ? 130 : 0, minimum: avatar ? 130 : 0),
        AgentPaneRow(slot: .conversation, ideal: 400, minimum: 100),
      ]
    }

    private func fit(_ rows: [AgentPaneRow], _ available: CGFloat) -> [AgentPaneSlot: CGFloat] {
      AgentPaneFit.heights(rows: rows, available: available, spacing: spacing)
    }

    @Test func aRoomyColumnShowsEveryRowAtItsHeight() {
      let heights = fit(rows(), 900)
      #expect(heights[.stage] == 130)
      #expect(heights[.task] == 34 && heights[.banner] == 40)
      #expect(heights[.conversation] == 900 - 130 - 34 - 40 - 3 * spacing)
    }

    @Test func rowsAreGivenUpInTheOrderTheRuleSays() {
      // Everything at its minimum needs this much; each row less than that drops one more.
      let all = fit(rows(), 34 + 40 + 130 + 100 + 3 * spacing)
      #expect(all[.stage] == 130)
      let noStage = fit(rows(), 34 + 40 + 130 + 100 + 3 * spacing - 1)
      #expect(noStage[.stage] == nil && noStage[.task] == 34)
      let noTask = fit(rows(), 34 + 40 + 100 + 2 * spacing - 1)
      #expect(noTask[.task] == nil && noTask[.banner] == 40)
      let onlyTheConversation = fit(rows(), 120)
      #expect(onlyTheConversation[.banner] == nil)
      #expect(onlyTheConversation[.conversation] == 120)
    }

    @Test func theBannerOfARecordStaysAndTheConversationGivesUpItsHeight() {
      let height = 40 + spacing + 30
      #expect(fit(rows(), height)[.banner] == nil)
      let record = AgentPaneFit.heights(
        rows: rows(), available: height, spacing: spacing, isRecord: true)
      #expect(record[.banner] == 40 && record[.conversation] == 30)
      #expect(record[.stage] == nil && record[.task] == nil)
    }

    @Test func theConversationNeverGetsLessThanItsMinimum() {
      for available in stride(from: CGFloat(0), through: 700, by: 7) {
        let heights = fit(rows(), available)
        #expect((heights[.conversation] ?? 0) >= 100, "available \(available)")
        let shown = heights.filter { $0.value > 0 }
        let total = shown.values.reduce(0, +) + spacing * CGFloat(max(0, shown.count - 1))
        if available >= 100 { #expect(total <= available + 0.001, "available \(available)") }
      }
    }
  }
#endif
