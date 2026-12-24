import SoyehtClient
import SwiftUI

/// The task toolbar's controls. `TaskToolbarDensity` decides which of them show and which carry
/// a label; neither ever wraps its text.
struct TaskViewToggle: View {
  @Binding var mode: TaskViewMode
  let showsLabels: Bool

  var body: some View {
    HStack(spacing: MacTheme.Space.x2) {
      choice(.board, icon: "square.grid.2x2")
      choice(.list, icon: "list.bullet")
    }
    .padding(MacTheme.Space.x3).background(MacTheme.well, in: Capsule())
  }

  private func choice(_ value: TaskViewMode, icon: String) -> some View {
    Button {
      mode = value
    } label: {
      Label {
        if showsLabels { Text(value.rawValue).lineLimit(1).fixedSize() }
      } icon: {
        Image(systemName: icon)
      }
      .help(value.rawValue)
      .font(MacTheme.ui(MacTheme.TypeScale.control, weight: mode == value ? .bold : .semibold))
      .foregroundStyle(mode == value ? MacTheme.ink : MacTheme.muted)
      .padding(.horizontal, MacTheme.Space.x12).padding(.vertical, MacTheme.Space.x6)
      .background(mode == value ? MacTheme.face : Color.clear, in: Capsule())
    }.buttonStyle(.plain)
  }
}

/// The flat secondary pill of a toolbar chip or of the dispatch menu's label.
struct TaskToolbarLabel: View {
  let title: String
  let icon: String
  let showsTitle: Bool

  init(_ title: String, icon: String, showsTitle: Bool) {
    self.title = title
    self.icon = icon
    self.showsTitle = showsTitle
  }

  var body: some View {
    HStack(spacing: MacTheme.Space.x5) {
      Image(systemName: icon).font(
        .system(size: DesignTokens.Glyph.taskToolbarIcon, weight: .semibold))
      if showsTitle {
        Text(title).font(MacTheme.ui(MacTheme.TypeScale.control, weight: .bold))
          .lineLimit(1).fixedSize()
      }
      Image(systemName: "chevron.down").font(
        .system(size: DesignTokens.Glyph.taskToolbarChevron, weight: .semibold)
      )
      .foregroundStyle(MacTheme.muted)
    }
    .foregroundStyle(MacTheme.ink)
    .panePill(fill: MacTheme.well)
  }
}

extension View {
  /// A column of the task board: at least as wide and tall as the tokens say, then what the
  /// board gives it.
  func taskColumnFrame() -> some View {
    frame(
      minWidth: DesignTokens.Layout.taskColumnWidth, maxWidth: .infinity,
      minHeight: DesignTokens.Layout.taskColumnMinHeight, alignment: .top)
  }

  func taskSheetFrame() -> some View {
    frame(
      width: DesignTokens.Layout.taskSheetWidth, height: DesignTokens.Layout.taskSheetHeight,
      alignment: .topLeading)
  }

  func attentionPopoverFrame() -> some View {
    frame(width: DesignTokens.Layout.attentionPopoverWidth)
  }
}
