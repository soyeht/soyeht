import Observation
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

/// How wide a menu that was given no width is drawn: what its longest row needs on one line,
/// between `menu.minWidth` and `menu.maxWidth`. A row that needs more wraps its title and its
/// description, so nothing a person reads to choose is cut.
public enum FloatingMenuWidth {
  public static func fitting(_ longestRow: Double) -> Double {
    min(max(longestRow, Double(DesignTokens.Menu.minWidth)), Double(DesignTokens.Menu.maxWidth))
  }
}

/// Draws a menu at its width (`FloatingMenuWidth`, or `width`) and hands that width down, so the
/// height is measured with the text already wrapped.
private struct FloatingMenuColumn: Layout {
  let width: CGFloat?

  func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
    guard let menu = subviews.first else { return .zero }
    let drawn =
      width
      ?? CGFloat(FloatingMenuWidth.fitting(Double(menu.sizeThatFits(.unspecified).width)))
    let fitted = menu.sizeThatFits(ProposedViewSize(width: drawn, height: proposal.height))
    return CGSize(width: drawn, height: fitted.height)
  }

  func placeSubviews(
    in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
  ) {
    subviews.first?.place(
      at: bounds.origin, proposal: ProposedViewSize(width: bounds.width, height: bounds.height))
  }
}

/// The keys a menu answers to, by the hardware key code of the arrows, Return and the keypad's.
/// A key held with Command, Control, Option or Shift is not the menu's.
enum FloatingMenuKey: Equatable, Sendable {
  case up, down, choose

  init?(keyCode: UInt16, hasModifiers: Bool = false) {
    guard !hasModifiers else { return nil }
    switch keyCode {
    case 126: self = .up
    case 125: self = .down
    case 36, 76: self = .choose
    default: return nil
    }
  }
}

#if os(macOS)
  extension FloatingMenuKey {
    static let ignoredModifiers: NSEvent.ModifierFlags = [.command, .control, .option, .shift]

    init?(event: NSEvent) {
      self.init(
        keyCode: event.keyCode,
        hasModifiers: !event.modifierFlags.intersection(Self.ignoredModifiers).isEmpty)
    }
  }
#endif

/// The live highlight and choices of a floating menu, kept in a reference so the key monitor
/// always acts on the choices currently on screen.
@MainActor @Observable
final class FloatingMenuKeyboard {
  var highlighted: Int?
  @ObservationIgnored private(set) var choices: [FloatingMenuChoice]

  init(choices: [FloatingMenuChoice]) {
    self.choices = choices
    self.highlighted = FloatingMenuHighlight.initial(
      chosen: choices.firstIndex { $0.selected }, count: choices.count)
  }

  func setChoices(_ choices: [FloatingMenuChoice]) {
    self.choices = choices
  }

  func clampHighlight() {
    if choices.isEmpty {
      highlighted = nil
    } else if let current = highlighted, current >= choices.count {
      highlighted = choices.count - 1
    } else if highlighted == nil {
      highlighted = FloatingMenuHighlight.initial(
        chosen: choices.firstIndex { $0.selected }, count: choices.count)
    }
  }

  func handle(_ key: FloatingMenuKey) {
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
  /// The name of the section this choice is the first of, drawn above it.
  let heading: String?
  let action: () -> Void

  public init(
    _ title: String, detail: String? = nil, systemImage: String? = nil, imageColor: Color? = nil,
    selected: Bool = false, destructive: Bool = false, enabled: Bool = true,
    heading: String? = nil, action: @escaping () -> Void
  ) {
    self.heading = heading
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

/// A menu of `choices`: a column that is `menu.padding` from the edge, as wide as
/// `FloatingMenuWidth` says (a popover with a form passes a width), inside the floating surface
/// of a menu. A column taller than `menu.maxHeight` scrolls and follows the highlight. One row is
/// highlighted, with the `hover` fill, by the pointer or the arrows, as in a system menu; Return
/// chooses it and Escape closes the menu. A list that has a check reserves its slot so values line
/// up.
public struct FloatingMenu: View {
  let width: CGFloat?
  let casts: Bool
  let choices: [FloatingMenuChoice]
  @State private var keyboard: FloatingMenuKeyboard
  @Environment(\.dismiss) private var dismiss
  #if os(macOS)
    @State private var keys: Any?
    @State private var window = WindowReference()
  #endif

  public init(width: CGFloat? = nil, casts: Bool = true, choices: [FloatingMenuChoice]) {
    self.width = width
    self.casts = casts
    self.choices = choices
    _keyboard = State(initialValue: FloatingMenuKeyboard(choices: choices))
  }

  #if os(macOS)
    /// The arrows and Return, read while the menu is open. The popover's window is the key one, so
    /// a local monitor sees them, and others that are not the menu's (`WindowReference`);
    /// `onKeyPress` and `onMoveCommand` did not fire in it.
    private func startKeys() {
      let window = window
      let keyboard = keyboard
      keys = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { event in
        guard let key = FloatingMenuKey(event: event),
          let source = event.window.map(ObjectIdentifier.init)
        else { return event }
        let own = MainActor.assumeIsolated { window.take(source) { keyboard.handle(key) } }
        return own ? nil : event
      }
    }

    private func stopKeys() {
      if let keys { NSEvent.removeMonitor(keys) }
      keys = nil
    }
  #endif

  public var body: some View {
    let _ = keyboard.setChoices(choices)
    FloatingMenuColumn(width: width) {
      ScrollViewReader { proxy in
        ScrollView {
          VStack(alignment: .leading, spacing: DesignTokens.Space.x2) {
            ForEach(choices.indices, id: \.self) { index in
              let choice = choices[index]
              if let heading = choice.heading {
                Text(heading)
                  .font(PaneInteriorFont.ui(DesignTokens.TypeScale.control, weight: .semibold))
                  .foregroundStyle(SoyehtThemeColors.active.secondary)
                  .padding(.horizontal, DesignTokens.Space.x10)
                  .padding(.top, DesignTokens.Space.x6)
                  .accessibilityAddTraits(.isHeader)
              }
              FloatingMenuRow(
                choice.title, detail: choice.detail, systemImage: choice.systemImage,
                imageColor: choice.imageColor, selected: choice.selected, reservesCheck: true,
                destructive: choice.destructive, highlighted: keyboard.highlighted == index,
                onHover: { keyboard.highlighted = index }, action: choice.action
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
        .onChange(of: keyboard.highlighted) { _, index in
          if let index { proxy.scrollTo(index) }
        }
        .onChange(of: choices.count) { _, _ in keyboard.clampHighlight() }
      }
      .padding(DesignTokens.Menu.padding)
    }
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
        .padding(.vertical, DesignTokens.Space.x6)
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
          .fixedSize(horizontal: false, vertical: true)
        if let detail {
          Text(detail)
            .font(PaneInteriorFont.ui(DesignTokens.TypeScale.control))
            .foregroundStyle(colors.secondary)
            .fixedSize(horizontal: false, vertical: true)
        }
      }
      Spacer(minLength: DesignTokens.Space.x8)
      if let trailing {
        Text(trailing).font(PaneInteriorFont.ui(DesignTokens.TypeScale.control))
          .foregroundStyle(colors.secondary).fixedSize()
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
