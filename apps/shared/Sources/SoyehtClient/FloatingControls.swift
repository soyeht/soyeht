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
      .floatingHairline(in: shape, color: role == .secondary ? nil : Color.clear)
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
  /// `well`, which becomes an `accent` border of `control.focusWidth` while the field has the focus. The caller pads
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
      .floatingHairline(
        in: shape, color: focused ? colors.accent : nil,
        width: focused ? DesignTokens.Control.focusWidth : DesignTokens.Floating.hairlineWidth
      )
  }
}

/// A choice between a few ways, in place of the stock segmented control, which draws the system
/// accent: a flat `well` groove, and the chosen way in `ink` on a `face` pill.
public struct FloatingSegments<Choice: Hashable>: View {
  private let label: String
  private let choices: [Choice]
  @Binding private var selection: Choice
  private let title: (Choice) -> String

  /// `label` names the group for VoiceOver.
  public init(
    _ label: String, choices: [Choice], selection: Binding<Choice>,
    title: @escaping (Choice) -> String
  ) {
    self.label = label
    self.choices = choices
    _selection = selection
    self.title = title
  }

  public var body: some View {
    let colors = SoyehtThemeColors.active
    HStack(spacing: DesignTokens.Space.x2) {
      ForEach(choices, id: \.self) { choice in
        let chosen = choice == selection
        Button {
          selection = choice
        } label: {
          Text(title(choice))
            .font(PaneInteriorFont.ui(DesignTokens.TypeScale.caption, weight: .semibold))
            .foregroundStyle(chosen ? colors.ink : colors.secondary)
            .padding(.horizontal, DesignTokens.Space.x12)
            .padding(.vertical, DesignTokens.Space.x6)
            .background(chosen ? colors.face : Color.clear, in: Capsule())
            .contentShape(Capsule())
        }
        .buttonStyle(.plain)
        .paletteFocusRing(Capsule())
        .accessibilityAddTraits(chosen ? .isSelected : [])
      }
    }
    .padding(DesignTokens.Space.x3)
    .background(colors.well, in: Capsule())
    .accessibilityElement(children: .contain)
    .accessibilityLabel(label)
  }
}
