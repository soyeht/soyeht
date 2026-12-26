import SoyehtProtocol
import SwiftUI

/// What an agent pane shows under its header: the task row, a banner that says why the agent is
/// not running, the avatar's stage and controls when the pane is its workspace's avatar pane, and
/// the conversation. The avatar is at the left of the other rows when the pane is wide enough for
/// the conversation beside it, above them otherwise (`AvatarPlacement`, the same rule as the
/// Windows and Linux app). One view for every host and for the tests that
/// measure it, so the floor of an agent pane (`PaneLayoutFloorFormula`) and the column the pane
/// draws are checked against each other (`PaneContentFloorTests`) and cannot drift apart.
///
/// The conversation is the elastic part: its transcript takes what the rest leaves. A pane never
/// draws more than it has, so when the rows together need more than the body, the rows that can
/// be spared go first, in `AgentPaneFit.giveUpOrder`: the avatar, then the task row and the
/// banner. The composer and the buttons of a request that waits are never given up, and neither is
/// the banner of a record, whose session runs on another computer.
public struct AgentPaneColumn<TaskRow: View, Banner: View, Stage: View, Harness: View>: View {
  let client: EngineClient
  let pane: Pane
  let isVisible: Bool
  let style: AgentConversationStyle
  let avatar: AvatarPaneSession?
  let openAvatarSettings: () -> Void
  @ViewBuilder let task: TaskRow
  @ViewBuilder let banner: Banner
  /// The width the conversation needs to show its composer with the send button: the avatar
  /// is beside it only while the pane leaves it that much.
  let conversationMinimumWidth: CGFloat
  /// The host's stage for the avatar. It fills the square the column gives it
  /// (`AvatarPaneStage` with `docked`).
  let stage: (AvatarPaneSession) -> Stage
  @ViewBuilder let harnessControl: Harness

  public init(
    client: EngineClient, pane: Pane, isVisible: Bool, style: AgentConversationStyle,
    avatar: AvatarPaneSession?, openAvatarSettings: @escaping () -> Void,
    conversationMinimumWidth: CGFloat, @ViewBuilder task: () -> TaskRow,
    @ViewBuilder banner: () -> Banner,
    stage: @escaping (AvatarPaneSession) -> Stage,
    @ViewBuilder harnessControl: () -> Harness
  ) {
    self.client = client
    self.pane = pane
    self.isVisible = isVisible
    self.style = style
    self.avatar = avatar
    self.openAvatarSettings = openAvatarSettings
    self.conversationMinimumWidth = conversationMinimumWidth
    self.task = task()
    self.banner = banner()
    self.stage = stage
    self.harnessControl = harnessControl()
  }

  public var body: some View {
    AgentPaneLayout(
      hasAvatar: avatar != nil, conversationMinimumWidth: conversationMinimumWidth,
      isRecord: MoveRecord.isOf(pane)
    ) {
      slot(.task) { task }
      slot(.banner) { banner }
      slot(.stage) {
        if let avatar {
          // Keyed on the session: a session made again, for another avatar or the same, is
          // another stage, which is told it is shown.
          stage(avatar).id(ObjectIdentifier(avatar))
        }
      }
      slot(.controls) {
        if let avatar {
          AvatarDockControls(session: avatar, style: style, openSettings: openAvatarSettings)
        }
      }
      slot(.conversation) {
        AgentConversationView(
          client: client, paneId: pane.paneId, isVisible: isVisible,
          showsConfiguration: false, style: style, hidesComposerOfRecord: true,
          harnessControl: { harnessControl })
      }
    }
    .padding(
      EdgeInsets(
        top: PaneLayoutContentMetrics.agentBodyTopInset,
        leading: PaneLayoutContentMetrics.agentBodyHorizontalInset, bottom: 0,
        trailing: PaneLayoutContentMetrics.agentBodyHorizontalInset)
    )
    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
  }

  /// A row of the column: one view for the layout, empty when the row has nothing to show.
  private func slot<Content: View>(
    _ slot: AgentPaneSlot, @ViewBuilder content: () -> Content
  ) -> some View {
    AgentPaneSlotLayout { ZStack(alignment: .top) { content() } }
      .clipped()
      .layoutValue(key: AgentPaneSlotKey.self, value: slot)
  }
}
