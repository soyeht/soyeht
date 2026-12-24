import SoyehtTheme
import SwiftUI

#if os(macOS)
  import AppKit
#endif

/// Which row a menu highlights (ADR 0191): `step` rows from the highlighted one, never past either
/// end, and the first row when none is.
public enum FloatingMenuHighlight {
  public static func moved(from highlighted: Int?, by step: Int, count: Int) -> Int? {
    guard count > 0 else { return nil }
    guard let highlighted else { return 0 }
    return min(count - 1, max(0, highlighted + step))
  }

  /// The row a menu opens on: the chosen one, else the first.
  public static func initial(chosen: Int?, count: Int) -> Int? {
    count > 0 ? min(chosen ?? 0, count - 1) : nil
  }
}

/// The keys a menu answers to, by the hardware key code of the arrows, Return and the keypad's.
enum FloatingMenuKey: Equatable, Sendable {
  case up, down, choose

  init?(keyCode: UInt16) {
    switch keyCode {
    case 126: self = .up
    case 125: self = .down
    case 36, 76: self = .choose
    default: return nil
    }
  }
}

/// One choice of a floating menu. The menu builds its rows from these, so the highlight is an
/// index into the data it was given.
public struct FloatingMenuChoice {
  let title: String
  let detail: String?
  let systemImage: String?
  let imageColor: Color?
  let selected: Bool
  let destructive: Bool
  let enabled: Bool
  let action: () -> Void

  public init(
    _ title: String, detail: String? = nil, systemImage: String? = nil, imageColor: Color? = nil,
    selected: Bool = false, destructive: Bool = false, enabled: Bool = true,
    action: @escaping () -> Void
  ) {
    self.title = title
    self.detail = detail
    self.systemImage = systemImage
    self.imageColor = imageColor
    self.selected = selected
    self.destructive = destructive
    self.enabled = enabled
    self.action = action
  }
}

/// A menu of `choices`: a column that is `menu.padding` from the edge, between `menu.minWidth` and
/// `menu.maxWidth` wide (a popover with a form passes a width), inside the floating surface
/// of a menu. A column taller than `menu.maxHeight` scrolls and follows the highlight. One row is
/// highlighted, with the `hover` fill, by the pointer or the arrows, as in a system menu; Return
/// chooses it and Escape closes the menu. A list that has a check reserves its slot so values line
/// up.
public struct FloatingMenu: View {
  let width: CGFloat?
  let casts: Bool
  let choices: [FloatingMenuChoice]
  @State private var highlighted: Int?
  @Environment(\.dismiss) private var dismiss
  #if os(macOS)
    @State private var keys: Any?
    @State private var window = WindowReference()
  #endif

  public init(width: CGFloat? = nil, casts: Bool = true, choices: [FloatingMenuChoice]) {
    self.width = width
    self.casts = casts
    self.choices = choices
    _highlighted = State(
      initialValue: FloatingMenuHighlight.initial(
        chosen: choices.firstIndex { $0.selected }, count: choices.count))
  }

  #if os(macOS)
    /// The arrows and Return, read while the menu is open. The popover's window is the key one, so
    /// a local monitor sees them, and those of every other window, which are not the menu's;
    /// `onKeyPress` and `onMoveCommand` did not fire in it.
    private func startKeys() {
      let window = window
      keys = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { event in
        guard let key = FloatingMenuKey(keyCode: event.keyCode),
          let source = event.window.map(ObjectIdentifier.init)
        else { return event }
        let own = MainActor.assumeIsolated {
          guard source == window.window.map(ObjectIdentifier.init) else { return false }
          handle(key)
          return true
        }
        return own ? nil : event
      }
    }

    private func stopKeys() {
      if let keys { NSEvent.removeMonitor(keys) }
      keys = nil
    }

    private func handle(_ key: FloatingMenuKey) {
      switch key {
      case .up:
        highlighted = FloatingMenuHighlight.moved(from: highlighted, by: -1, count: choices.count)
      case .down:
        highlighted = FloatingMenuHighlight.moved(from: highlighted, by: 1, count: choices.count)
      case .choose:
        if let highlighted, choices.indices.contains(highlighted), choices[highlighted].enabled {
          choices[highlighted].action()
        }
      }
    }
  #endif

  public var body: some View {
    ScrollViewReader { proxy in
      ScrollView {
        VStack(alignment: .leading, spacing: DesignTokens.Space.x2) {
          ForEach(choices.indices, id: \.self) { index in
            let choice = choices[index]
            FloatingMenuRow(
              choice.title, detail: choice.detail, systemImage: choice.systemImage,
              imageColor: choice.imageColor, selected: choice.selected, reservesCheck: true,
              destructive: choice.destructive, highlighted: highlighted == index,
              onHover: { highlighted = index }, action: choice.action
            )
            .disabled(!choice.enabled)
            .id(index)
          }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
      }
      .scrollIndicators(.automatic)
      .frame(maxHeight: DesignTokens.Menu.maxHeight - 2 * DesignTokens.Menu.padding)
      .fixedSize(horizontal: false, vertical: true)
      .onChange(of: highlighted) { _, index in
        if let index { proxy.scrollTo(index) }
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
    #if os(macOS)
      .background(HostWindowReader(reference: window))
      .onExitCommand { dismiss() }
      .onAppear { startKeys() }
      .onDisappear { stopKeys() }
    #endif
  }
}

/// A row of a floating menu: 32 high (44 with a second line), the `hover` fill while highlighted
/// (by the pointer, or by the menu's arrows), and, when chosen, a 16 px check in `accent` at the trailing edge with the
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
  /// `true` when a menu highlights this row; `nil` when the row stands alone and shows the pointer.
  let highlighted: Bool?
  let onHover: () -> Void
  @State private var hovering = false

  public init(
    _ title: String, detail: String? = nil, systemImage: String? = nil, imageColor: Color? = nil,
    trailing: String? = nil,
    selected: Bool = false, reservesCheck: Bool = false, destructive: Bool = false,
    highlighted: Bool? = nil, onHover: @escaping () -> Void = {}, action: @escaping () -> Void
  ) {
    self.highlighted = highlighted
    self.onHover = onHover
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
    Button(action: action) {
      content(colors)
        .padding(.horizontal, DesignTokens.Space.x10)
        .frame(
          maxWidth: .infinity,
          minHeight: detail == nil
            ? DesignTokens.Menu.rowHeight : DesignTokens.Menu.rowHeightDetail,
          alignment: .leading
        )
        .background((highlighted ?? hovering) && isEnabled ? colors.hover : Color.clear, in: shape)
        .contentShape(shape)
    }
    .buttonStyle(.plain)
    .focusEffectDisabled()
    .opacity(isEnabled ? 1 : PaneInteriorMetrics.disabledOpacity)
    .onHover { inside in
      hovering = inside
      if inside, isEnabled { onHover() }
    }
    .accessibilityAddTraits(selected ? .isSelected : [])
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
