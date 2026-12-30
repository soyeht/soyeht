import SwiftUI

/// The avatar screen as the content of a sheet, with the model it draws: a sheet that has unsaved
/// choices does not close by a swipe or a click outside. The Mac and the phone present it and add
/// what is theirs (the Mac's sheet surface, the phone's detent).
public struct AvatarSettingsSheet: View {
  let style: AgentConversationStyle
  let close: () -> Void
  @State private var model: AvatarSettingsModel

  public init(
    client: EngineClient, workspaceId: String, style: AgentConversationStyle,
    close: @escaping () -> Void
  ) {
    self.style = style
    self.close = close
    _model = State(initialValue: AvatarSettingsModel(client: client, workspaceId: workspaceId))
  }

  public var body: some View {
    AvatarSettingsScreen(model: model, style: style, close: close)
      .interactiveDismissDisabled(model.hasChanges || model.isSaving)
      .closesOnEscape { if !model.isSaving { close() } }
  }
}
