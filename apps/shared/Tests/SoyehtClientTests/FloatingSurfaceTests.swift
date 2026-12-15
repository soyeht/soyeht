import SoyehtTheme
import Testing

@testable import SoyehtClient

/// The rules of a floating surface (ADR 0191) that the Mac and the shared views draw with, the
/// same as the Windows and Linux app's `neo::floating`.
@Test func aFloatingSurfaceCastsTwoInkShadowsBelowAndNoLightHalo() {
  for kind in [FloatingSurfaceKind.menu, .sheet] {
    let shadows = kind.shadows
    #expect(shadows.count == 2)
    for shadow in shadows {
      #expect(shadow.offset > 0)
      #expect(shadow.opacity < 0.5)
      #expect(shadow.blur > 0)
    }
    // The tight ambient shadow first, then the soft key one: it reaches further.
    #expect(shadows[1].offset > shadows[0].offset)
    #expect(shadows[1].blur > shadows[0].blur)
  }
  #expect(FloatingSurfaceKind.sheet.shadows[1].offset > FloatingSurfaceKind.menu.shadows[1].offset)
  #expect(FloatingSurfaceKind.menu.shadows[1].opacity == Double(DesignTokens.Floating.menuOpacity))
  #expect(
    FloatingSurfaceKind.sheet.shadows[1].opacity == Double(DesignTokens.Floating.sheetOpacity))
}

@Test func aMenuIsRoundedAsAControlAndASheetAsAPanel() {
  #expect(FloatingSurfaceKind.menu.radius == DesignTokens.Radius.control)
  #expect(FloatingSurfaceKind.sheet.radius == DesignTokens.Radius.panel)
}

/// The colour a floating surface casts is the dark end of every palette: the ink where the ink is
/// darker than the face, else the palette's own `well` (a dark palette's ink is a light colour).
@Test func theCastColourIsTheDarkEndOfEveryPalette() {
  func brightness(_ hex: String) -> Double {
    let value = UInt32(hex.dropFirst(), radix: 16) ?? 0
    return 0.2126 * Double((value >> 16) & 0xFF) + 0.7152 * Double((value >> 8) & 0xFF)
      + 0.0722 * Double(value & 0xFF)
  }
  for theme in TerminalColorTheme.allCases {
    let palette = theme.palette
    #expect(
      brightness(palette.cast) < brightness(palette.face), "\(theme.rawValue)")
    #expect(palette.cast == palette.ink || palette.cast == palette.well, "\(theme.rawValue)")
    if palette.isDark { #expect(palette.cast == palette.well, "\(theme.rawValue)") }
  }
}
