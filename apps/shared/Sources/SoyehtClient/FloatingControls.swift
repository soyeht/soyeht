import SoyehtTheme
import SwiftUI

/// The controls inside a floating surface (ADR 0191): flat, 32 high, and nothing raised or inset.
/// A button is an `ink` fill (one per surface), a hairline, or bare text; a field is `canvas`
/// under a hairline; a menu row has the `hover` fill and, when chosen, a check and no fill.

/// A button of a floating surface. `primary` is the one answer the surface exists for, `secondary`
/// is a hairline, `ghost` has no border and `danger` is a ghost in the danger red.
public struct FloatingButtonStyle: ButtonStyle {
  public enum Role: Sendable { case primary, secondary, ghost, danger }

  let role: Role

  public init(_ role: Role) { self.role = role }

  public func makeBody(configuration: Configuration) -> some View {
    FloatingButton(role: role, label: configuration.label, pressed: configuration.isPressed)
  }
}

extension ButtonStyle where Self == FloatingButtonStyle {
  /// `ink` fill, `face` label: Save, Start, Switch.
  public static var floatingPrimary: FloatingButtonStyle { FloatingButtonStyle(.primary) }
  /// A hairline of `well`, `ink` label: Cancel, Install, Add key.
  public static var floatingSecondary: FloatingButtonStyle { FloatingButtonStyle(.secondary) }
  /// No border: Test, Remove, row actions.
  public static var floatingGhost: FloatingButtonStyle { FloatingButtonStyle(.ghost) }
  /// No border, the danger red: Close workspace, Remove download.
  public static var floatingDanger: FloatingButtonStyle { FloatingButtonStyle(.danger) }
}

private struct FloatingButton<Label: View>: View {
  @Environment(\.isEnabled) private var isEnabled
  let role: FloatingButtonStyle.Role
  let label: Label
  let pressed: Bool

  var body: some View {
    let colors = SoyehtThemeColors.active
    let shape = RoundedRectangle(cornerRadius: DesignTokens.Control.radius, style: .continuous)
    label
      .font(PaneInteriorFont.ui(DesignTokens.TypeScale.caption, weight: .semibold))
      .foregroundStyle(foreground(colors))
      .padding(.horizontal, DesignTokens.Space.x14)
      .frame(height: DesignTokens.Control.height)
      .background(role == .primary ? colors.ink : Color.clear, in: shape)
      .overlay { if role == .secondary { shape.strokeBorder(colors.well, lineWidth: 1) } }
      .contentShape(shape)
      .opacity(isEnabled ? (pressed ? PaneInteriorMetrics.pressedOpacity : 1) : disabledOpacity)
  }

  private var disabledOpacity: Double { PaneInteriorMetrics.disabledOpacity }

  private func foreground(_ colors: SoyehtThemeColorSet) -> Color {
    switch role {
    case .primary: colors.face
    case .secondary, .ghost: colors.ink
    case .danger: colors.danger
    }
  }
}

extension View {
  /// The box of a text field, a search field or a select: 32 high, `canvas` under a hairline of
  /// `well`, which becomes a 1.5 px `accent` border while the field has the focus. The caller pads
  /// what it holds. A text area passes `minimumHeight` instead of the fixed height.
  public func floatingField(focused: Bool = false, textArea: Bool = false) -> some View {
    modifier(FloatingField(focused: focused, textArea: textArea))
  }
}

private struct FloatingField: ViewModifier {
  let focused: Bool
  let textArea: Bool

  func body(content: Content) -> some View {
    let colors = SoyehtThemeColors.active
    let shape = RoundedRectangle(cornerRadius: DesignTokens.Control.radius, style: .continuous)
    content
      .font(PaneInteriorFont.ui(DesignTokens.TypeScale.caption, weight: .medium))
      .padding(.horizontal, DesignTokens.Space.x10)
      .frame(minHeight: DesignTokens.Control.height)
      .frame(height: textArea ? nil : DesignTokens.Control.height)
      .background(colors.canvas, in: shape)
      .overlay {
        shape.strokeBorder(focused ? colors.accent : colors.well, lineWidth: focused ? 1.5 : 1)
      }
  }
}

/// The rows of a menu or popover: a column that is `menu.padding` from the edge, between
/// `menu.minWidth` and `menu.maxWidth` wide (a popover with a form passes `popoverWidth`), inside
/// the floating surface of a menu.
public struct FloatingMenu<Content: View>: View {
  let width: CGFloat?
  let casts: Bool
  @ViewBuilder let content: Content

  public init(width: CGFloat? = nil, casts: Bool = true, @ViewBuilder content: () -> Content) {
    self.width = width
    self.casts = casts
    self.content = content()
  }

  public var body: some View {
    VStack(alignment: .leading, spacing: DesignTokens.Space.x2) { content }
      .padding(DesignTokens.Menu.padding)
      .frame(width: width)
      .frame(
        minWidth: width == nil ? DesignTokens.Menu.minWidth : nil,
        maxWidth: width == nil ? DesignTokens.Menu.maxWidth : nil, alignment: .leading
      )
      .fixedSize(horizontal: width == nil, vertical: true)
      .floatingSurface(.menu, casts: casts)
  }
}

/// A row of a floating menu: 32 high (44 with a second line), the `hover` fill under the pointer,
/// and, when chosen, a 16 px check in `accent` at the trailing edge with the label in 600 and no
/// fill. A list that has a check reserves its slot (`reservesCheck`) so values line up. A disabled
/// row is dimmed and has no hover; a destructive one is in the danger red.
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
  @State private var hovering = false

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
    Button(action: action) {
      HStack(spacing: DesignTokens.Space.x10) {
        if let systemImage {
          Image(systemName: systemImage)
            .font(.system(size: DesignTokens.Menu.iconSize - 2, weight: .medium))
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
            .font(.system(size: DesignTokens.Menu.checkSize - 4, weight: .semibold))
            .foregroundStyle(colors.accent)
            .frame(width: DesignTokens.Menu.checkSize, height: DesignTokens.Menu.checkSize)
        } else if reservesCheck {
          Color.clear.frame(width: DesignTokens.Menu.checkSize, height: DesignTokens.Menu.checkSize)
        }
      }
      .padding(.horizontal, DesignTokens.Space.x10)
      .frame(
        maxWidth: .infinity,
        minHeight: detail == nil ? DesignTokens.Menu.rowHeight : DesignTokens.Menu.rowHeightDetail,
        alignment: .leading
      )
      .background(hovering && isEnabled ? colors.hover : Color.clear, in: shape)
      .contentShape(shape)
    }
    .buttonStyle(.plain)
    .focusEffectDisabled()
    .opacity(isEnabled ? 1 : PaneInteriorMetrics.disabledOpacity)
    .onHover { hovering = $0 }
    .accessibilityAddTraits(selected ? .isSelected : [])
  }
}

/// A section header of a menu: sentence case in `secondary`, never capitals, never `muted`.
public struct FloatingMenuHeader: View {
  let title: String

  public init(_ title: String) { self.title = title }

  public var body: some View {
    Text(title)
      .font(PaneInteriorFont.ui(DesignTokens.TypeScale.small, weight: .semibold))
      .foregroundStyle(SoyehtThemeColors.secondary)
      .padding(.horizontal, DesignTokens.Space.x10)
      .padding(.top, DesignTokens.Space.x8).padding(.bottom, DesignTokens.Space.x4)
      .accessibilityAddTraits(.isHeader)
  }
}

/// A hairline of `well` between two groups of a menu: use a header or a separator, not both.
public struct FloatingMenuSeparator: View {
  public init() {}

  public var body: some View {
    Rectangle().fill(SoyehtThemeColors.well).frame(height: 1)
      .padding(.vertical, DesignTokens.Space.x4)
  }
}
