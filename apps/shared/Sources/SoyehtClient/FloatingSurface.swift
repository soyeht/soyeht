import SoyehtTheme
import SwiftUI

/// What a floating surface is: a menu, popover or tooltip, or a sheet and Preferences. The two
/// differ in their radius and in how far they lift (ADR 0191, the `floating` tokens).
public enum FloatingSurfaceKind: Sendable {
  case menu
  case sheet
}

/// One ink shadow below a surface: its opacity, its offset down and the design tool's blur (the
/// radius SwiftUI draws is half of it).
public struct FloatingShadow: Equatable, Sendable {
  public let opacity: Double
  public let offset: CGFloat
  public let blur: CGFloat
}

extension FloatingSurfaceKind {
  public var radius: CGFloat {
    switch self {
    case .menu: DesignTokens.Radius.control
    case .sheet: DesignTokens.Radius.panel
    }
  }

  /// The tight ambient shadow, then the soft key one below it: all a floating surface casts, and
  /// never a light halo. A dark palette casts its `well`, which lifts a surface less than ink does
  /// a light one, so it has stronger opacities (`floating.dark*Opacity`).
  public func shadows(dark: Bool) -> [FloatingShadow] {
    let ambient = FloatingShadow(
      opacity: dark
        ? DesignTokens.Floating.darkAmbientOpacity : DesignTokens.Floating.ambientOpacity,
      offset: DesignTokens.Floating.ambientOffset, blur: DesignTokens.Floating.ambientBlur)
    switch self {
    case .menu:
      return [
        ambient,
        FloatingShadow(
          opacity: dark ? DesignTokens.Floating.darkMenuOpacity : DesignTokens.Floating.menuOpacity,
          offset: DesignTokens.Floating.menuOffset, blur: DesignTokens.Floating.menuBlur),
      ]
    case .sheet:
      return [
        ambient,
        FloatingShadow(
          opacity: dark
            ? DesignTokens.Floating.darkSheetOpacity : DesignTokens.Floating.sheetOpacity,
          offset: DesignTokens.Floating.sheetOffset, blur: DesignTokens.Floating.sheetBlur),
      ]
    }
  }
}

extension SoyehtThemePalette {
  /// Whether the palette casts its `well` and not its `ink`: the generated `cast` role is the ink
  /// on a light palette, and a palette's ink is never its well (`neo::is_dark` on the desktop).
  var castsWell: Bool { cast != ink }
}

/// The opacity of the scrim behind a sheet (`floating.scrimOpacity`, stronger on a dark palette).
func floatingScrimOpacity(dark: Bool) -> Double {
  Double(dark ? DesignTokens.Floating.darkScrimOpacity : DesignTokens.Floating.scrimOpacity)
}

extension View {
  /// A floating surface (a menu, popover, tooltip, sheet or Preferences): a flat `face`, a 1 px
  /// hairline of `well` and one ink shadow below. Nothing inside it is raised or inset. The one
  /// modifier every such surface of the Mac and the shared views uses. A surface a system popover
  /// or window frames passes `casts: false`: the system draws the shadow around its own frame, and
  /// ours would be clipped by it.
  public func floatingSurface(_ kind: FloatingSurfaceKind, casts: Bool = true) -> some View {
    modifier(FloatingSurface(kind: kind, casts: casts))
  }

  /// The 1 px line a floating surface, a secondary button, a field or a toggle draws around its
  /// shape: `well` by default, or the `color` of its state. One helper, so the width is a token.
  public func floatingHairline<S: InsettableShape>(
    in shape: S, color: Color? = nil, width: CGFloat = DesignTokens.Floating.hairlineWidth
  ) -> some View {
    overlay { shape.strokeBorder(color ?? SoyehtThemeColors.active.well, lineWidth: width) }
  }

  /// The scrim behind a sheet: the cast colour over the whole window.
  public func floatingScrim() -> some View {
    modifier(FloatingScrim())
  }
}

private struct FloatingSurface: ViewModifier {
  let kind: FloatingSurfaceKind
  let casts: Bool

  func body(content: Content) -> some View {
    let colors = SoyehtThemeColors.active
    let shadows = kind.shadows(dark: SoyehtThemeColors.palette.castsWell)
    let shape = RoundedRectangle(cornerRadius: kind.radius, style: .continuous)
    content
      .clipShape(shape)
      .background {
        let base = shape.fill(colors.face)
        if casts {
          base.shadow(
            color: colors.cast.opacity(shadows[0].opacity),
            radius: shadows[0].blur / 2, x: 0, y: shadows[0].offset
          )
          .shadow(
            color: colors.cast.opacity(shadows[1].opacity),
            radius: shadows[1].blur / 2, x: 0, y: shadows[1].offset)
        } else {
          base
        }
      }
      .floatingHairline(in: shape)
  }
}

private struct FloatingScrim: ViewModifier {
  func body(content: Content) -> some View {
    content.background(
      SoyehtThemeColors.cast.opacity(
        floatingScrimOpacity(dark: SoyehtThemeColors.palette.castsWell)))
  }
}
