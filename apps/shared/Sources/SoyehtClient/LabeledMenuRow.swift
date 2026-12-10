import SwiftUI

/// A label and a menu: they share a line while they fit; at an accessibility text size the menu
/// goes under the label, which then keeps its whole word. The line of the dictation screen's
/// language and of the avatar screen's choices.
struct LabeledMenuRow<Items: View>: View {
  let title: String
  let value: String
  let style: AgentConversationStyle
  let identifier: String
  @ViewBuilder let items: Items

  var body: some View {
    ViewThatFits(in: .horizontal) {
      HStack {
        label.fixedSize()
        Spacer()
        menu.fixedSize()
      }
      VStack(alignment: .leading, spacing: PaneInteriorMetrics.compactSpacing) {
        label
        menu
      }
      .frame(maxWidth: .infinity, alignment: .leading)
    }
  }

  private var label: some View { Text(title).font(style.bodyFont).foregroundStyle(style.ink) }

  private var menu: some View {
    Menu {
      items
    } label: {
      HStack(spacing: AgentComposerMetrics.chipSpacing) {
        Text(value).font(style.bodyFont).foregroundStyle(style.ink).lineLimit(1)
        Image(systemName: "chevron.up.chevron.down")
          .font(.system(size: AgentComposerMetrics.chevronSize))
          .foregroundStyle(style.secondary)
      }
    }
    .composerMenuStyle()
    .accessibilityLabel(title)
    .accessibilityValue(value)
    .accessibilityIdentifier(identifier)
  }
}
