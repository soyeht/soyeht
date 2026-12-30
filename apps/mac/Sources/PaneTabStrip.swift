import SoyehtClient
import SoyehtProtocol
import SwiftUI

/// The tab strip over panes shown one at a time: an adaptive writing companion in tabs, or the
/// tab group `PaneLayoutFit` makes when the panes do not fit the window side by side.
struct PaneTabStrip: View {
  let panes: [PaneOutline]
  let selectedPaneId: String?
  /// Prefix of the accessibility identifiers of the strip and of each tab.
  let identifier: String
  let onSelect: (String) -> Void

  var body: some View {
    TabStripScroll(shown: ShownTab(selectedPaneId, in: panes.map(\.paneId))) {
      HStack(spacing: MacTheme.Space.x6) {
        ForEach(panes, id: \.paneId) { pane in
          Button {
            onSelect(pane.paneId)
          } label: {
            Label(pane.name, systemImage: icon(for: pane))
              .font(MacTheme.ui(MacTheme.TypeScale.caption, weight: .semibold))
              .lineLimit(1)
              .padding(.horizontal, MacTheme.Space.x10)
              .frame(height: PaneLayoutContentMetrics.companionTabStripHeight - 8)
              .modifier(PaneTabSurface(selected: pane.paneId == selectedPaneId))
          }
          .buttonStyle(.plain)
          .accessibilityAddTraits(pane.paneId == selectedPaneId ? .isSelected : [])
          .accessibilityIdentifier("\(identifier)-\(pane.paneId)")
        }
      }
      .padding(.horizontal, MacTheme.Space.x4)
      .frame(height: PaneLayoutContentMetrics.companionTabStripHeight)
    }
    .background(MacTheme.canvas)
    .accessibilityIdentifier("\(identifier)s")
  }

  private func icon(for pane: PaneOutline) -> String {
    switch pane.mode {
    case .agent: "cpu"
    case .terminal: "terminal"
    default: "doc.text"
    }
  }
}

/// A row of tabs that scrolls sideways and brings the tab that shows into view, by the shortest way.
/// Its tabs are identified by their pane.
struct TabStripScroll<Tabs: View>: View {
  let shown: ShownTab?
  @ViewBuilder let tabs: Tabs

  var body: some View {
    ScrollViewReader { proxy in
      ScrollView(.horizontal) { tabs }
        .scrollIndicators(.hidden)
        .onChange(of: shown, initial: true) { _, shown in
          if let shown { proxy.scrollTo(shown.id) }
        }
    }
  }
}

private struct PaneTabSurface: ViewModifier {
  let selected: Bool

  func body(content: Content) -> some View {
    if selected {
      content.foregroundStyle(MacTheme.ink).paneWell(radius: MacTheme.Radius.pill)
    } else {
      content.foregroundStyle(MacTheme.secondary).contentShape(Capsule())
    }
  }
}
