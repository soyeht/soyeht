import SoyehtTheme
import SwiftUI
import Testing

@testable import SoyehtClient

/// The rules of a floating surface (ADR 0191) that the Mac and the shared views draw with, the
/// same as the Windows and Linux app's `neo::floating`.
@Test func aFloatingSurfaceCastsTwoInkShadowsBelowAndNoLightHalo() {
  for kind in [FloatingSurfaceKind.menu, .sheet] {
    let shadows = kind.shadows(dark: false)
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
  #expect(
    FloatingSurfaceKind.sheet.shadows(dark: false)[1].offset
      > FloatingSurfaceKind.menu.shadows(dark: false)[1].offset)
  #expect(
    FloatingSurfaceKind.menu.shadows(dark: false)[1].opacity
      == Double(DesignTokens.Floating.menuOpacity))
  #expect(
    FloatingSurfaceKind.sheet.shadows(dark: false)[1].opacity
      == Double(DesignTokens.Floating.sheetOpacity))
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

@Test func aMenuIsAsWideAsItsLongestRowNeedsBetweenItsLimits() {
  let least = Double(DesignTokens.Menu.minWidth)
  let most = Double(DesignTokens.Menu.maxWidth)
  #expect(FloatingMenuWidth.fitting(least - 1) == least)
  #expect(FloatingMenuWidth.fitting(least + 1) == least + 1)
  #expect(FloatingMenuWidth.fitting(most + 500) == most)
}

#if os(macOS)
  /// Past the greatest width a description wraps: the menu is as wide as a menu may be, and
  /// taller by the lines it needed, so none of it is cut.
  @MainActor @Test func aLongDescriptionWrapsInsteadOfBeingCut() {
    PaneInteriorRendering.registerFonts()
    func size(_ detail: String) -> CGSize {
      NSHostingView(
        rootView: FloatingMenu(
          casts: false, choices: [FloatingMenuChoice("Ask", detail: detail) {}])
      ).fittingSize
    }
    let short = size("Asks first.")
    let long = size(
      String(repeating: "Runs tools after the rules of the workspace, asking first. ", count: 3))
    #expect(long.width == DesignTokens.Menu.maxWidth)
    #expect(long.height > short.height + DesignTokens.Menu.rowHeight)
  }
#endif

@Test func theKeyboardMovesBetweenTheRowsOfAMenuAndStopsAtItsEnds() {
  #expect(FloatingMenuHighlight.moved(from: nil, by: 1, count: 4) == 0)
  #expect(FloatingMenuHighlight.moved(from: 0, by: 1, count: 4) == 1)
  #expect(FloatingMenuHighlight.moved(from: 3, by: 1, count: 4) == 3)
  #expect(FloatingMenuHighlight.moved(from: 0, by: -1, count: 4) == 0)
  #expect(FloatingMenuHighlight.moved(from: 2, by: -1, count: 4) == 1)
  #expect(FloatingMenuHighlight.moved(from: nil, by: 1, count: 0) == nil)
}

@Test func aMenuOpensOnItsChosenRowOrItsFirst() {
  #expect(FloatingMenuHighlight.initial(chosen: 2, count: 5) == 2)
  #expect(FloatingMenuHighlight.initial(chosen: nil, count: 5) == 0)
  #expect(FloatingMenuHighlight.initial(chosen: 9, count: 5) == 4)
  #expect(FloatingMenuHighlight.initial(chosen: nil, count: 0) == nil)
}

@Test func theLimitOfAMenuShowsAboutNineRows() {
  // The limit shows about eight to ten rows.
  let visible =
    (Double(DesignTokens.Menu.maxHeight) - 2 * Double(DesignTokens.Menu.padding))
    / Double(DesignTokens.Menu.rowHeight + DesignTokens.Space.x2)
  #expect((8...10).contains(Int(visible)))
}

@Test func aMenuAnswersToTheArrowsAndReturn() {
  #expect(FloatingMenuKey(keyCode: 126) == .up)
  #expect(FloatingMenuKey(keyCode: 125) == .down)
  #expect(FloatingMenuKey(keyCode: 36) == .choose)
  #expect(FloatingMenuKey(keyCode: 76) == .choose)
  #expect(FloatingMenuKey(keyCode: 0) == nil)
}

/// A dark palette casts its `well`, and the shadows and the scrim are stronger for it, as the
/// Windows and Linux app's `neo::floating` and `neo::scrim` (ADR 0191).
@Test func aDarkPaletteCastsStrongerShadowsAndAStrongerScrim() {
  for kind in [FloatingSurfaceKind.menu, .sheet] {
    let light = kind.shadows(dark: false)
    let dark = kind.shadows(dark: true)
    #expect(dark[0].opacity == Double(DesignTokens.Floating.darkAmbientOpacity))
    #expect(dark[0].opacity > light[0].opacity)
    #expect(dark[1].opacity > light[1].opacity)
    #expect(dark[1].offset == light[1].offset && dark[1].blur == light[1].blur)
  }
  #expect(floatingScrimOpacity(dark: true) > floatingScrimOpacity(dark: false))
  for theme in TerminalColorTheme.allCases {
    #expect(theme.palette.castsWell == theme.palette.isDark, "\(theme.rawValue)")
  }
}
