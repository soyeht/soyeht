#if os(macOS)
  import SwiftUI
  import Testing

  @testable import SoyehtClient
  @testable import SoyehtVoice

  /// The floor of a pane kind is what the layout believes the pane needs; the view is what it
  /// asks for. When the view asks for more than its floor, the layout gives it a slot too small
  /// and the pane draws past it. These tests measure the real view against the floor, for the
  /// states of the pane that change what it asks for.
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

    static func session() -> AvatarPaneSession {
      AvatarPaneSession(
        paneId: "p", workspaceId: "w", avatarId: "a1", host: AvatarPaneFakeHost(), stage: nil,
        preferences: scratchDefaults("pane-content-floor"),
        makeLoop: {
          VoiceLoopController(
            audio: FakeAudio(), recognizer: { LoopFakeRecognizer() }, synthesizer: FakeVoice(),
            activity: ScriptedActivity())
        })
    }

    /// The height the agent's rows report when the body is `height` tall.
    static func reportedHeight(
      body height: Double, avatar: AvatarPaneSession?, taskRow: Bool, permission: Bool = false,
      draft: String = "", idealHeight: Bool = false
    ) -> Double {
      let client = PaneInteriorFixture.client()
      if !permission { client.agentPanes[PaneInteriorFixture.paneId]?.permission = nil }
      AgentPromptDrafts.shared.set(draft, for: PaneInteriorFixture.paneId)
      defer { AgentPromptDrafts.shared.set("", for: PaneInteriorFixture.paneId) }
      let style = AgentConversationStyle.pane(
        SoyehtThemeColorSet(palette: SoyehtThemeColors.palette))
      let column = AgentPaneColumn(
        client: client, pane: client.pane(PaneInteriorFixture.paneId)!, isVisible: true,
        style: style, avatar: avatar, openAvatarSettings: {},
        // The Mac's task row is a card of exactly this height.
        task: {
          if taskRow { Color.clear.frame(height: PaneLayoutContentMetrics.agentTaskHeight) }
        },
        banner: { EmptyView() },
        stage: { session, body in
          AvatarPaneStage(session: session, style: style, background: .clear, bodyHeight: body)
        },
        harnessControl: { Text("Codex") })
      let rows = AgentPaneRows(column: column, bodyHeight: CGFloat(height))
      let size = PaneContentMeasure.reportedSize(
        of: rows, proposed: CGSize(width: bodyWidth, height: height), unbounded: idealHeight)
      return Double(size.height)
    }
  }

  @MainActor @Test(arguments: [false, true])
  func anAgentPaneFitsItsFloorWhateverItsRowsAre(taskRow: Bool) {
    let floor = AgentColumnBench.floorBodyHeight
    let session = AgentColumnBench.session()
    for (name, avatar) in [("plain", nil), ("avatar", session)] as [(String, AvatarPaneSession?)] {
      let needed = AgentColumnBench.reportedHeight(
        body: floor, avatar: avatar, taskRow: taskRow)
      #expect(
        needed <= floor, "\(name), task row \(taskRow): the rows need \(needed) of \(floor)")
    }
  }

  /// The avatar's stage gives way to the conversation as the pane gets shorter: at every height
  /// from the floor up, the rows fit the body, and above the floor the stage is shown.
  @MainActor @Test func anAvatarPaneFitsEveryBodyHeightFromItsFloorUp() {
    let session = AgentColumnBench.session()
    var height = AgentColumnBench.floorBodyHeight
    while height <= 1000 {
      for taskRow in [false, true] {
        let needed = AgentColumnBench.reportedHeight(
          body: height, avatar: session, taskRow: taskRow)
        #expect(needed <= height, "body \(height), task row \(taskRow): rows need \(needed)")
      }
      height += 23
    }
  }

  /// A long draft makes the composer grow, but it scrolls inside its own bound: it never asks
  /// for more than the floor leaves.
  @MainActor @Test func aLongDraftDoesNotMakeTheRowsAskForMore() {
    let floor = AgentColumnBench.floorBodyHeight
    let draft = (1...20).map { "line \($0)" }.joined(separator: "\n")
    let needed = AgentColumnBench.reportedHeight(
      body: floor, avatar: nil, taskRow: true, draft: draft)
    #expect(needed <= floor, "the rows need \(needed) of \(floor)")
  }

  /// A request that waits for the person is a row the agent needs to show whatever the pane's
  /// size. It is as tall as it is, so a pane at its floor holds it by scrolling it in the room
  /// the composer leaves: the composer is never pushed out, with the task row and the avatar too.
  @MainActor @Test(arguments: [false, true])
  func aPermissionRequestFitsTheFloorBesideEveryOtherRow(taskRow: Bool) {
    let floor = AgentColumnBench.floorBodyHeight
    let session = AgentColumnBench.session()
    for avatar in [nil, session] as [AvatarPaneSession?] {
      let needed = AgentColumnBench.reportedHeight(
        body: floor, avatar: avatar, taskRow: taskRow, permission: true)
      #expect(
        needed <= floor,
        "avatar \(avatar != nil), task row \(taskRow): the rows need \(needed) of \(floor)")
    }
  }

  /// Given room, the waiting row shows whole: the layout bounds it by the pane, not by a guess.
  @MainActor @Test func aPermissionRequestTakesItsWholeHeightWhenThePaneHasRoom() {
    let tall = 900.0
    let plain = AgentColumnBench.reportedHeight(
      body: tall, avatar: nil, taskRow: false, permission: false, idealHeight: true)
    let waiting = AgentColumnBench.reportedHeight(
      body: tall, avatar: nil, taskRow: false, permission: true, idealHeight: true)
    #expect(waiting - plain > 100, "the request adds \(waiting - plain) to the conversation")
  }
#endif
