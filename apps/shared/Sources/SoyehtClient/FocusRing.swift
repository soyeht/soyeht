import SoyehtTheme
import SwiftUI

/// The keyboard focus ring in a palette role instead of the system's blue. The ring is
/// `secondary`, which keeps 3:1 on `window`, `canvas` and `face` of every palette
/// (`contracts/test_design_roles.py`; `accent` does not on the `window` of the light ones), and it
/// stands just outside the control's `shape`, so it is seen around an `ink` fill too. It draws on
/// the Mac only: elsewhere the system's own effect stays.
extension View {
  /// The ring of a control that follows its own focus.
  public func paletteFocusRing(_ shape: some Shape) -> some View {
    modifier(FocusFollowingRing(shape: shape))
  }

  /// The ring of a control whose focus a screen already follows, as the workspace tabs do.
  public func paletteFocusRing(_ shape: some Shape, focused: Bool) -> some View {
    modifier(PaletteFocusRing(shape: shape, focused: focused))
  }
}

private struct FocusFollowingRing<Outline: Shape>: ViewModifier {
  let shape: Outline
  @FocusState private var focused: Bool

  func body(content: Content) -> some View {
    #if os(macOS)
      content.focused($focused).paletteFocusRing(shape, focused: focused)
    #else
      content
    #endif
  }
}

private struct PaletteFocusRing<Outline: Shape>: ViewModifier {
  let shape: Outline
  let focused: Bool

  func body(content: Content) -> some View {
    #if os(macOS)
      content.focusEffectDisabled().overlay {
        if focused {
          shape.stroke(
            SoyehtThemeColors.active.secondary, lineWidth: DesignTokens.Control.focusWidth
          )
          .padding(-DesignTokens.Space.x2)
          .allowsHitTesting(false)
          .accessibilityHidden(true)
        }
      }
    #else
      content
    #endif
  }
}
