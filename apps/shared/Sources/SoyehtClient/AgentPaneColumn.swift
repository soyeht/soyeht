import SoyehtProtocol
import SwiftUI

/// What an agent pane shows under its header, in the order it shows it: the task row, a banner
/// that says why the agent is not running, the avatar's stage and controls when the pane is its
/// workspace's avatar pane, and the conversation. One view for every host and for the tests that
/// measure it, so the floor of an agent pane (`PaneLayoutFloorFormula`) and the column the pane
/// draws are checked against each other (`PaneContentFloorTests`) and cannot drift apart.
///
/// The conversation is the elastic part: its transcript takes what the rest leaves. What the rest
/// needs is bounded by the floor, and the avatar's stage is the one part that gives way first
/// (`AvatarPaneRule.stageHeight`). The column reports its own height to the stage, which is why
/// it reads its size.
public struct AgentPaneColumn<TaskRow: View, Banner: View, Stage: View, Harness: View>: View {
  let client: EngineClient
  let pane: Pane
  let isVisible: Bool
  let style: AgentConversationStyle
  let avatar: AvatarPaneSession?
  let openAvatarSettings: () -> Void
  @ViewBuilder let task: TaskRow
  @ViewBuilder let banner: Banner
  /// The host's stage for the avatar, given the height of the pane's body.
  let stage: (AvatarPaneSession, CGFloat) -> Stage
  @ViewBuilder let harnessControl: Harness

  public init(
    client: EngineClient, pane: Pane, isVisible: Bool, style: AgentConversationStyle,
    avatar: AvatarPaneSession?, openAvatarSettings: @escaping () -> Void,
    @ViewBuilder task: () -> TaskRow, @ViewBuilder banner: () -> Banner,
    stage: @escaping (AvatarPaneSession, CGFloat) -> Stage,
    @ViewBuilder harnessControl: () -> Harness
  ) {
    self.client = client
    self.pane = pane
    self.isVisible = isVisible
    self.style = style
    self.avatar = avatar
    self.openAvatarSettings = openAvatarSettings
    self.task = task()
    self.banner = banner()
    self.stage = stage
    self.harnessControl = harnessControl()
  }

  public var body: some View {
    // The rows are given the height of the body and take at most that: a column whose rows ask
    // for more than the pane has is cut by the pane's shell, never drawn past it.
    GeometryReader { geometry in
      AgentPaneRows(column: self, bodyHeight: geometry.size.height)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
    }
  }
}

/// The rows of `AgentPaneColumn`, which report the height they need: the tests measure it against
/// the floor.
struct AgentPaneRows<TaskRow: View, Banner: View, Stage: View, Harness: View>: View {
  let column: AgentPaneColumn<TaskRow, Banner, Stage, Harness>
  let bodyHeight: CGFloat

  var body: some View {
    VStack(spacing: PaneLayoutContentMetrics.agentBodySpacing) {
      column.task
      column.banner
      if let avatar = column.avatar {
        // Keyed on the session: a session made again, for another avatar or the same, is
        // another stage, which is told it is shown.
        column.stage(avatar, bodyHeight).id(ObjectIdentifier(avatar))
        AvatarPaneControls(
          session: avatar, style: column.style, openSettings: column.openAvatarSettings)
      }
      AgentConversationView(
        client: column.client, paneId: column.pane.paneId, isVisible: column.isVisible,
        showsConfiguration: false, style: column.style,
        harnessControl: { column.harnessControl })
    }
    .padding(
      EdgeInsets(
        top: PaneLayoutContentMetrics.agentBodyTopInset,
        leading: PaneLayoutContentMetrics.agentBodyHorizontalInset, bottom: 0,
        trailing: PaneLayoutContentMetrics.agentBodyHorizontalInset))
  }
}
