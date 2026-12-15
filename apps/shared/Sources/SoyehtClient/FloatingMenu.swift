import SoyehtTheme
import SwiftUI

/// Where the keyboard focus goes in a menu of `count` rows (ADR 0191): `step` rows from the
/// focused one, never past either end, and the first row when none has it.
public enum FloatingMenuFocus {
  public static func moved(from focused: Int?, by step: Int, count: Int) -> Int? {
    guard count > 0 else { return nil }
    guard let focused else { return 0 }
    return min(count - 1, max(0, focused + step))
  }

  /// The row a menu opens on: the chosen one, else the first.
  public static func initial(chosen: Int?, count: Int) -> Int? {
    count > 0 ? min(chosen ?? 0, count - 1) : nil
  }
}

/// The rows of one open menu, in the order they appeared, and the one the keyboard is on. The
/// rows register themselves; the menu moves the focus between them.
@MainActor @Observable final class FloatingMenuNavigator {
  struct Entry: Equatable {
    let id: UUID
    let chosen: Bool
  }

  private(set) var entries: [Entry] = []
  var focused: UUID?

  func register(_ id: UUID, chosen: Bool) {
    guard !entries.contains(where: { $0.id == id }) else { return }
    entries.append(Entry(id: id, chosen: chosen))
  }

  func unregister(_ id: UUID) {
    entries.removeAll { $0.id == id }
    if focused == id { focused = nil }
  }

  func move(by step: Int) {
    let current = focused.flatMap { id in entries.firstIndex { $0.id == id } }
    guard let next = FloatingMenuFocus.moved(from: current, by: step, count: entries.count) else {
      return
    }
    focused = entries[next].id
  }

  func focusInitial() {
    let chosen = entries.firstIndex { $0.chosen }
    guard let index = FloatingMenuFocus.initial(chosen: chosen, count: entries.count) else {
      return
    }
    focused = entries[index].id
  }
}

extension EnvironmentValues {
  @Entry var floatingMenuNavigator: FloatingMenuNavigator?
}

/// The rows of a menu or popover: a column that is `menu.padding` from the edge, between
/// `menu.minWidth` and `menu.maxWidth` wide (a popover with a form passes `popoverWidth`), inside
/// the floating surface of a menu. A column taller than `menu.maxHeight` scrolls. The arrows move
/// between the rows, Return chooses and Escape closes; the row the keyboard is on has the same
/// fill as the one under the pointer.
public struct FloatingMenu<Content: View>: View {
  let width: CGFloat?
  let casts: Bool
  @ViewBuilder let content: Content
  @State private var navigator = FloatingMenuNavigator()
  @Environment(\.dismiss) private var dismiss

  public init(width: CGFloat? = nil, casts: Bool = true, @ViewBuilder content: () -> Content) {
    self.width = width
    self.casts = casts
    self.content = content()
  }

  public var body: some View {
    ScrollViewReader { proxy in
      ScrollView {
        VStack(alignment: .leading, spacing: DesignTokens.Space.x2) { content }
          .frame(maxWidth: .infinity, alignment: .leading)
      }
      .scrollIndicators(.automatic)
      .frame(maxHeight: DesignTokens.Menu.maxHeight - 2 * DesignTokens.Menu.padding)
      .fixedSize(horizontal: false, vertical: true)
      .onChange(of: navigator.focused) { _, id in
        if let id { proxy.scrollTo(id) }
      }
    }
    .padding(DesignTokens.Menu.padding)
    .frame(width: width)
    .frame(
      minWidth: width == nil ? DesignTokens.Menu.minWidth : nil,
      maxWidth: width == nil ? DesignTokens.Menu.maxWidth : nil, alignment: .leading
    )
    .fixedSize(horizontal: width == nil, vertical: true)
    .floatingSurface(.menu, casts: casts)
    .environment(\.floatingMenuNavigator, navigator)
    .onExitCommand { dismiss() }
    .task {
      // Rows register as they appear: the keyboard starts on the chosen one once they have.
      await Task.yield()
      navigator.focusInitial()
    }
  }
}

/// A row of a floating menu: 32 high (44 with a second line), the `hover` fill under the pointer
/// or the keyboard, and, when chosen, a 16 px check in `accent` at the trailing edge with the
/// label in 600 and no fill. A list that has a check reserves its slot (`reservesCheck`) so values
/// line up. A disabled row is dimmed and has no hover; a destructive one is in the danger red.
public struct FloatingMenuRow: View {
  let title: String
  let detail: String?
  let systemImage: String?
  let imageColor: Color?
  let trailing: String?
  let selected: Bool
  let reservesCheck: Bool
  let destructive: Bool
  let action: () -> Void
  @Environment(\.isEnabled) private var isEnabled
  @Environment(\.floatingMenuNavigator) private var navigator
  @State private var hovering = false
  @State private var id = UUID()
  @FocusState private var focused: Bool

  public init(
    _ title: String, detail: String? = nil, systemImage: String? = nil, imageColor: Color? = nil,
    trailing: String? = nil,
    selected: Bool = false, reservesCheck: Bool = false, destructive: Bool = false,
    action: @escaping () -> Void
  ) {
    self.title = title
    self.detail = detail
    self.systemImage = systemImage
    self.imageColor = imageColor
    self.trailing = trailing
    self.selected = selected
    self.reservesCheck = reservesCheck
    self.destructive = destructive
    self.action = action
  }

  public var body: some View {
    let colors = SoyehtThemeColors.active
    let shape = RoundedRectangle(cornerRadius: DesignTokens.Menu.rowRadius, style: .continuous)
    content(colors)
      .padding(.horizontal, DesignTokens.Space.x10)
      .frame(
        maxWidth: .infinity,
        minHeight: detail == nil ? DesignTokens.Menu.rowHeight : DesignTokens.Menu.rowHeightDetail,
        alignment: .leading
      )
      .background((hovering || focused) && isEnabled ? colors.hover : Color.clear, in: shape)
      .contentShape(shape)
      .onTapGesture { if isEnabled { action() } }
      .focusable(isEnabled)
      .focused($focused)
      .focusEffectDisabled()
      .onKeyPress(.upArrow) { move(-1) }
      .onKeyPress(.downArrow) { move(1) }
      .onKeyPress(.return) { choose() }
      .onKeyPress(.space) { choose() }
      .opacity(isEnabled ? 1 : PaneInteriorMetrics.disabledOpacity)
      .onHover { hovering = $0 }
      .id(id)
      .onAppear { if isEnabled { navigator?.register(id, chosen: selected) } }
      .onDisappear { navigator?.unregister(id) }
      .onChange(of: navigator?.focused) { _, now in focused = now == id }
      .onChange(of: focused) { _, now in if now { navigator?.focused = id } }
      .accessibilityElement(children: .combine)
      .accessibilityAddTraits(selected ? [.isButton, .isSelected] : .isButton)
      .accessibilityAction { if isEnabled { action() } }
  }

  private func move(_ step: Int) -> KeyPress.Result {
    guard let navigator else { return .ignored }
    navigator.move(by: step)
    return .handled
  }

  private func choose() -> KeyPress.Result {
    guard isEnabled else { return .ignored }
    action()
    return .handled
  }

  private func content(_ colors: SoyehtThemeColorSet) -> some View {
    HStack(spacing: DesignTokens.Space.x10) {
      if let systemImage {
        Image(systemName: systemImage)
          .font(.system(size: DesignTokens.Menu.iconGlyphSize, weight: .medium))
          .foregroundStyle(destructive ? colors.danger : imageColor ?? colors.secondary)
          .frame(width: DesignTokens.Menu.iconSize, height: DesignTokens.Menu.iconSize)
      }
      VStack(alignment: .leading, spacing: DesignTokens.Space.x1) {
        Text(title)
          .font(
            PaneInteriorFont.ui(
              DesignTokens.TypeScale.caption, weight: selected ? .semibold : .medium)
          )
          .foregroundStyle(destructive ? colors.danger : colors.ink)
          .lineLimit(1)
        if let detail {
          Text(detail)
            .font(PaneInteriorFont.ui(DesignTokens.TypeScale.control))
            .foregroundStyle(colors.secondary).lineLimit(1)
        }
      }
      Spacer(minLength: DesignTokens.Space.x8)
      if let trailing {
        Text(trailing).font(PaneInteriorFont.ui(DesignTokens.TypeScale.control))
          .foregroundStyle(colors.secondary).lineLimit(1)
      }
      if selected {
        Image(systemName: "checkmark")
          .font(.system(size: DesignTokens.Menu.checkGlyphSize, weight: .semibold))
          .foregroundStyle(colors.accent)
          .frame(width: DesignTokens.Menu.checkSize, height: DesignTokens.Menu.checkSize)
      } else if reservesCheck {
        Color.clear.frame(width: DesignTokens.Menu.checkSize, height: DesignTokens.Menu.checkSize)
      }
    }
  }
}
