import SwiftUI

/// Metrics of the approved flat pane interior ("Apple limpo", design/soyeht-desktop.pen,
/// frames "Interior da pane · APROVADO"). The pane shell is the only raised surface; cards,
/// rows and controls inside it are flat.
public enum PaneInteriorMetrics {
  public static let cardRadius: CGFloat = DesignTokens.PaneInterior.cardRadius
  public static let composerRadius: CGFloat = DesignTokens.PaneInterior.composerRadius
  public static let wellRadius: CGFloat = DesignTokens.PaneInterior.wellRadius
  public static let cardPadding: CGFloat = DesignTokens.PaneInterior.cardPadding
  /// The phone's wider margin around the transcript and its cards.
  public static let phoneInset: CGFloat = DesignTokens.PaneInterior.phoneInset
  public static let cardVerticalPadding: CGFloat = DesignTokens.PaneInterior.cardVerticalPadding
  public static let stackSpacing: CGFloat = DesignTokens.PaneInterior.stackSpacing
  public static let compactSpacing: CGFloat = DesignTokens.PaneInterior.compactSpacing
  public static let tightSpacing: CGFloat = DesignTokens.PaneInterior.tightSpacing
  public static let rowSpacing: CGFloat = DesignTokens.PaneInterior.rowSpacing
  public static let rowVerticalPadding: CGFloat = DesignTokens.PaneInterior.rowVerticalPadding
  public static let separatorWidth: CGFloat = DesignTokens.PaneInterior.separatorWidth
  public static let sendButtonSize: CGFloat = DesignTokens.PaneInterior.sendButtonSize
  /// The smallest side of a control a finger presses.
  public static let touchTarget: CGFloat = DesignTokens.PaneInterior.touchTarget
  /// The side of a small icon-only control where a pointer, not a finger, presses it.
  public static let iconButtonSize: CGFloat = DesignTokens.PaneInterior.iconButtonSize
  /// What shows the end of the newest message at the end of a transcript: its sender, a line of
  /// its text and the room under it.
  public static let newestMessageRoom: CGFloat = DesignTokens.PaneInterior.newestMessageRoom
  public static let pillHorizontalPadding: CGFloat = DesignTokens.PaneInterior.pillHorizontalPadding
  public static let pillVerticalPadding: CGFloat = DesignTokens.PaneInterior.pillVerticalPadding
  /// Type sizes of the approved interior: Inter for prose and controls, mono for code.
  public static let bodyPointSize: CGFloat = DesignTokens.PaneInterior.bodyPointSize
  public static let captionPointSize: CGFloat = DesignTokens.PaneInterior.captionPointSize
  public static let headingPointSize: CGFloat = DesignTokens.PaneInterior.headingPointSize
  public static let monoPointSize: CGFloat = DesignTokens.PaneInterior.monoPointSize
  public static let monoSmallPointSize: CGFloat = DesignTokens.PaneInterior.monoSmallPointSize
  public static let pressedOpacity = Double(DesignTokens.PaneInterior.pressedOpacity)
  public static let disabledOpacity = Double(DesignTokens.PaneInterior.disabledOpacity)
}

/// A flat pill button: `primary` is `ink` with `face` text, `secondary` is `well` with `ink`
/// text, and `destructive` is `well` with `danger` text. No shadow in any state.
public struct PanePillButtonStyle: ButtonStyle {
  public enum Role: Sendable { case primary, secondary, destructive }

  let role: Role
  let font: Font
  let ink: Color
  let face: Color
  let well: Color
  let danger: Color
  private var wraps = false

  public init(
    _ role: Role, font: Font, ink: Color, face: Color, well: Color, danger: Color
  ) {
    self.role = role
    self.font = font
    self.ink = ink
    self.face = face
    self.well = well
    self.danger = danger
  }

  public init(_ role: Role, style: AgentConversationStyle) {
    self.init(
      role, font: style.controlFont.weight(.bold), ink: style.ink, face: style.face,
      well: style.well, danger: style.danger)
  }

  /// The same pill in another role.
  func with(_ role: Role) -> PanePillButtonStyle {
    var copy = PanePillButtonStyle(
      role, font: font, ink: ink, face: face, well: well, danger: danger)
    copy.wraps = wraps
    return copy
  }

  /// The same pill, wrapping its label across lines when `wraps` is set.
  func wrapping(_ wraps: Bool) -> PanePillButtonStyle {
    var copy = self
    copy.wraps = wraps
    return copy
  }

  public func makeBody(configuration: Configuration) -> some View {
    PanePill(
      label: configuration.label, pressed: configuration.isPressed, font: font,
      foreground: foreground, fill: role == .primary ? ink : well, wraps: wraps)
  }

  private var foreground: Color {
    switch role {
    case .primary: face
    case .secondary: ink
    case .destructive: danger
    }
  }
}

private struct PanePill<Label: View>: View {
  @Environment(\.isEnabled) private var isEnabled
  let label: Label
  let pressed: Bool
  let font: Font
  let foreground: Color
  let fill: Color
  let wraps: Bool

  var body: some View {
    label
      .font(font)
      .foregroundStyle(foreground)
      .lineLimit(wraps ? nil : 1)
      .multilineTextAlignment(.leading)
      .fixedSize(horizontal: false, vertical: wraps)
      .panePill(fill: fill)
      .opacity(
        !isEnabled
          ? PaneInteriorMetrics.disabledOpacity
          : pressed ? PaneInteriorMetrics.pressedOpacity : 1)
  }
}

/// The circular send button of the approved composer: `ink` fill, `face` arrow, no shadow.
public struct PaneSendButtonLabel: View {
  let ink: Color
  let face: Color
  let font: Font

  public init(ink: Color, face: Color, font: Font) {
    self.ink = ink
    self.face = face
    self.font = font
  }

  public var body: some View {
    Image(systemName: "arrow.up")
      .font(font)
      .foregroundStyle(face)
      .frame(
        width: PaneInteriorMetrics.sendButtonSize, height: PaneInteriorMetrics.sendButtonSize
      )
      .background(ink, in: Circle())
  }
}

extension View {
  /// A flat card inside a pane: a filled rounded rectangle, no border and no shadow.
  public func paneInteriorFill(
    _ color: Color, radius: CGFloat = PaneInteriorMetrics.cardRadius
  ) -> some View {
    background(color, in: RoundedRectangle(cornerRadius: radius, style: .continuous))
  }

  /// The shape of a flat pill: its padding and a capsule of `fill`. `PanePillButtonStyle` draws
  /// with it, and so does a menu's label, which takes no button style.
  public func panePill(fill: Color) -> some View {
    padding(.horizontal, PaneInteriorMetrics.pillHorizontalPadding)
      .padding(.vertical, PaneInteriorMetrics.pillVerticalPadding)
      .background(fill, in: Capsule())
      .contentShape(Capsule())
  }

  /// A thin separator under a row, as between the approved tool rows.
  public func paneInteriorSeparator(_ color: Color) -> some View {
    overlay(alignment: .bottom) {
      Rectangle().fill(color).frame(height: PaneInteriorMetrics.separatorWidth)
    }
  }
}

/// Draws the label as it is, also while disabled, and dims it only while pressed. `.plain` fades
/// a disabled label: the composer's send keeps the approved full `ink`, and a row that cannot be
/// chosen yet keeps words that can be read.
struct UnfadedButtonStyle: ButtonStyle {
  func makeBody(configuration: Configuration) -> some View {
    configuration.label.opacity(configuration.isPressed ? PaneInteriorMetrics.pressedOpacity : 1)
  }
}
