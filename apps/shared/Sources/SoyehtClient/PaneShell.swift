import SwiftUI

/// The pane shell of the approved frames (design/soyeht-desktop.pen, every pane card): a `face`
/// card with corner radius 20 and two outer shadows, `shadow-dark` at (5, 5) and `shadow-light`
/// at (−5, −5), both with blur 10. It is the only neumorphic surface a pane draws.
public enum PaneShellMetrics {
  public static let cornerRadius: CGFloat = DesignTokens.PaneShell.cornerRadius
  public static let shadowOffset: CGFloat = DesignTokens.PaneShell.shadowOffset
  public static let shadowBlur: CGFloat = DesignTokens.PaneShell.shadowBlur
  /// The width of the `accent` rim round a pane that was just sent a message by another agent.
  public static let flowRimWidth: CGFloat = DesignTokens.PaneShell.flowRimWidth
  /// How long that rim takes to appear and to go; Reduce Motion makes it instant.
  public static let flowRimFadeSeconds: Double = DesignTokens.PaneShell.flowRimFadeSeconds
  /// How far the shell's shadows reach past the card (offset plus blur). The approved frames
  /// draw this whole halo, so nothing around a pane may clip it.
  public static var halo: CGFloat { shadowOffset + shadowBlur }
}

private struct PaneSlotKey: EnvironmentKey {
  static let defaultValue: CGSize? = nil
}

extension EnvironmentValues {
  /// The size of the card the layout gave the pane being drawn (its footprint, which the shell
  /// fills). Nil outside a laid-out grid.
  var paneSlotSize: CGSize? {
    get { self[PaneSlotKey.self] }
    set { self[PaneSlotKey.self] = newValue }
  }
}

extension View {
  /// Tells the pane shells below this view the size of the card the layout gave their pane. A
  /// shell takes exactly that size, whatever its content measures: a pane whose content asks for
  /// more is cut at the card (`PaneShell`), and never grows past its slot onto a neighbour. The
  /// value is inherited by everything below, a sheet or a popover too: content presented from a
  /// pane that draws a shell of its own must pass `nil` to leave the slot.
  public func paneSlot(_ size: CGSize?) -> some View {
    environment(\.paneSlotSize, size)
  }
}

/// Draws the shell behind a pane. SwiftUI's shadow radius is half the design tool's blur: the
/// rendered halo matches the approved frames pixel for pixel at the pane edges.
///
/// The card is the size of its slot (`paneSlot`), not the size its content asks for: a stack
/// whose children together need more than the slot reports that larger size, and a card drawn at
/// it would sit on the neighbouring pane. The content is then clipped to the card, so whatever a
/// pane's chrome fails to fit is cut at the card's edge and never paints over a neighbouring pane
/// or into the gap that holds the halos. The shadows sit in the background, outside the clip.
public struct PaneShell: ViewModifier {
  @Environment(\.paneSlotSize) private var slot

  let face: Color
  let shadowDark: Color
  let shadowLight: Color

  public init(colors: SoyehtThemeColorSet) {
    face = colors.face
    shadowDark = colors.shadowDark
    shadowLight = colors.shadowLight
  }

  private var cardShape: RoundedRectangle {
    RoundedRectangle(cornerRadius: PaneShellMetrics.cornerRadius, style: .continuous)
  }

  @ViewBuilder private func bounded(_ content: Content) -> some View {
    if let slot {
      // A shell inside this one is not the slot's: the slot is read once.
      content.environment(\.paneSlotSize, nil)
        .frame(width: slot.width, height: slot.height, alignment: .topLeading)
    } else {
      content
    }
  }

  public func body(content: Content) -> some View {
    bounded(content).clipShape(cardShape).background {
      cardShape
        .fill(face)
        .compositingGroup()
        .shadow(
          color: shadowLight, radius: PaneShellMetrics.shadowBlur / 2,
          x: -PaneShellMetrics.shadowOffset, y: -PaneShellMetrics.shadowOffset
        )
        .shadow(
          color: shadowDark, radius: PaneShellMetrics.shadowBlur / 2,
          x: PaneShellMetrics.shadowOffset, y: PaneShellMetrics.shadowOffset)
    }
  }
}

extension View {
  public func paneShell(_ colors: SoyehtThemeColorSet) -> some View {
    modifier(PaneShell(colors: colors))
  }
}

/// Hosts laid-out panes. Panes that fit are drawn in place, so every shell's shadow reaches into
/// the gaps and margins around it; only content that overflows sits in a scroll view, which
/// clips by nature. A scroll view must not wrap panes that fit: AppKit clips its document view.
public struct PaneLayoutContainer<Content: View>: View {
  let overflowAxes: Axis.Set
  let size: CGSize
  let contentSize: CGSize
  @ViewBuilder let content: Content

  public init(
    overflowAxes: Axis.Set, size: CGSize, contentSize: CGSize,
    @ViewBuilder content: () -> Content
  ) {
    self.overflowAxes = overflowAxes
    self.size = size
    self.contentSize = contentSize
    self.content = content()
  }

  public var body: some View {
    let placed = content.frame(
      width: contentSize.width, height: contentSize.height, alignment: .topLeading)
    Group {
      if overflowAxes.isEmpty {
        placed
      } else {
        ScrollView(overflowAxes, showsIndicators: true) { placed }
          .scrollBounceBehavior(.basedOnSize)
          .overlayScrollersWithin()
      }
    }
    .frame(width: size.width, height: size.height, alignment: .topLeading)
  }
}
