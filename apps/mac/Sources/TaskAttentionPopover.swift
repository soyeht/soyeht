import SoyehtClient
import SoyehtProtocol
import SwiftUI

/// The "need you" popover of the task surface: a floating surface, not part of the pane.
struct AttentionPopover: View {
  let items: [AttentionItem]
  let workspaceId: String
  let openPane: (String) -> Void

  var body: some View {
    VStack(alignment: .leading, spacing: MacTheme.Space.x14) {
      Text(TaskPresentation.needYou(items.count))
        .font(MacTheme.ui(MacTheme.TypeScale.caption, weight: .semibold))
      if items.isEmpty {
        Text("Nothing needs your attention.")
          .font(MacTheme.ui(MacTheme.TypeScale.caption)).foregroundStyle(MacTheme.secondary)
      } else {
        ScrollView {
          VStack(alignment: .leading, spacing: MacTheme.Space.x14) {
            ForEach(items, id: \.attentionId) { item in
              VStack(alignment: .leading, spacing: MacTheme.Space.x8) {
                FilePathText(item.message, workspaceId: workspaceId)
                  .font(MacTheme.ui(MacTheme.TypeScale.control))
                  .fixedSize(horizontal: false, vertical: true)
                Button("Go to pane") { openPane(item.paneId) }.buttonStyle(.floatingSecondary)
              }
              .padding(MacTheme.Space.x12)
              .floatingHairline(in: RoundedRectangle(cornerRadius: DesignTokens.Control.radius))
            }
          }
          .frame(maxWidth: .infinity, alignment: .leading)
        }
        .scrollBounceBehavior(.basedOnSize)
        .frame(maxHeight: DesignTokens.Layout.needsYouListMaximumHeight)
        .fixedSize(horizontal: false, vertical: true)
      }
    }.padding(MacTheme.Space.x20).attentionPopoverFrame().background(MacTheme.face).foregroundStyle(
      MacTheme.ink)
  }
}
