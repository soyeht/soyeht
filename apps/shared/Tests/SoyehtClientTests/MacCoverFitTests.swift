#if os(macOS)
  import SoyehtTheme
  import SwiftUI
  import Testing

  @testable import SoyehtClient

  /// Every cover of the window that had a fixed width of its own.
  private let covers: [MacSheetKind] = [
    .editorPalette, .needsYou, .pairRequest, .crashNotice, .newTask,
  ]

  /// The width a cover is drawn at in a window `window` wide.
  @MainActor private func drawn(_ kind: MacSheetKind, window: Double) -> Double {
    let cover = Color.clear.frame(maxWidth: .infinity).frame(height: 10).macCover(kind)
    return Double(
      NSHostingController(rootView: cover).sizeThatFits(in: CGSize(width: window, height: 558))
        .width)
  }

  @MainActor @Test(arguments: covers)
  func aCoverIsNeverWiderThanTheWindowLessItsMargin(kind: MacSheetKind) {
    let designed = MacSheetLayoutPolicy().preferredSize(for: kind).width
    let margin = Double(DesignTokens.Layout.coverWindowInset)
    for window in [375.0, 446, 592, 720, 1440] {
      #expect(drawn(kind, window: window) == min(designed, window - 2 * margin), "\(window)")
    }
  }

  @Test func theCoversKeepTheirDesignedWidths() {
    let policy = MacSheetLayoutPolicy()
    #expect(covers.map { policy.preferredSize(for: $0).width } == [620, 560, 420, 380, 560])
  }
#endif
