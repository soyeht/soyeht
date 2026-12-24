#if os(macOS)
  import AppKit
  import SwiftUI
  import Testing

  @testable import SoyehtTheme

  /// A drawing has the faces the app bundles from the first one on. A test that drew before another
  /// had registered them got the system's face, and the same button had two sizes in one run.
  ///
  /// Registering is for the whole process, so a drawing without the faces can be seen only when
  /// nothing registered them before: run alone, on a Mac that has not every face installed.
  @MainActor @Test func aDrawingHasTheBundledFacesWhateverRanBefore() throws {
    let families = [
      DesignTokens.Fonts.chrome, DesignTokens.Fonts.ui, DesignTokens.Fonts.mono,
      DesignTokens.Fonts.screenplay, DesignTokens.Fonts.reading,
    ]
    func drawings() throws -> [Data] {
      try families.map { family in
        let text = Text("Allow once").font(.custom(family, size: 24))
        let bitmap = try #require(
          PaneInteriorRendering.bitmap(text, size: CGSize(width: 200, height: 40), turns: 1))
        return try #require(bitmap.representation(using: .png, properties: [:]))
      }
    }
    let first = try drawings()
    PaneInteriorRendering.registerFonts()
    for (family, (before, after)) in zip(families, zip(first, try drawings())) {
      #expect(before == after, "\(family) is drawn in another face the first time")
    }
  }
#endif
