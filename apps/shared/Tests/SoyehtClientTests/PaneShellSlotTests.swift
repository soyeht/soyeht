#if os(macOS)
  import AppKit
  import SwiftUI
  import Testing

  @testable import SoyehtClient

  /// A pane's card is the size of the slot the layout gave it, whatever its content asks for.
  /// A stack whose rows together need more than the slot reports that larger size; a shell drawn
  /// around it grew past its slot and sat on the pane below. This is the guard for every kind of
  /// pane: it does not depend on a floor being right.
  @MainActor @Suite struct PaneShellSlotTests {
    private let colors = SoyehtThemeColorSet(palette: TerminalColorTheme.neoMilk.palette)
    private let slot = CGSize(width: 320, height: 240)

    /// A pane body whose rows need three times the slot's height.
    private func greedyBody() -> some View {
      VStack(spacing: 0) {
        ForEach(0..<3, id: \.self) { _ in
          Color(red: 1, green: 0, blue: 0).frame(height: slot.height)
        }
      }
      .padding(PaneLayoutContentMetrics.paneCardInset)
    }

    @Test func aShellWithASlotIsTheSlotWhateverItsContentAsksFor() {
      let size = PaneContentMeasure.reportedSize(
        of: greedyBody().paneShell(colors).paneSlot(slot),
        proposed: CGSize(width: slot.width, height: slot.height))
      #expect(
        size.height == slot.height, "the card reports \(size.height) for a slot of \(slot.height)")
      #expect(size.width == slot.width)
    }

    @Test func aShellWithNoSlotStillTakesItsContent() {
      // The reason the slot exists: without it the card is as tall as its rows.
      let size = PaneContentMeasure.reportedSize(
        of: greedyBody().paneShell(colors),
        proposed: CGSize(width: slot.width, height: slot.height))
      #expect(size.height > slot.height)
    }

    /// Two panes in a column: the first asks for far more than its slot. The gap between them stays
    /// clear of its paint, and the second pane starts where the layout put it.
    @Test func aPaneThatAsksForMoreNeverPaintsIntoTheGapOrOntoItsNeighbour() throws {
      let gap = PaneLayoutSpacing.paneGap
      let margin = PaneLayoutSpacing.outerMargin
      let size = CGSize(
        width: slot.width + 2 * margin, height: 2 * slot.height + gap + 2 * margin)
      let view = VStack(spacing: gap) {
        greedyBody().paneShell(colors).paneSlot(slot).frame(width: slot.width, height: slot.height)
        Color.clear.frame(width: slot.width, height: slot.height).paneShell(colors)
      }
      .frame(width: size.width, height: size.height)
      .background(colors.canvas)
      let bitmap = try #require(PaneInteriorRendering.bitmap(view, size: size))
      let x = size.width / 2
      // The first card ends at margin + slot.height; its neighbour starts a gap later.
      let gapTop = margin + slot.height
      for y in stride(from: gapTop + 1, to: gapTop + gap - 1, by: 2) {
        let (red, green, blue) = pixel(bitmap, x: x, y: y)
        #expect(!(red > 200 && green < 80 && blue < 80), "paint in the gap at y = \(y)")
      }
      let (red, green, blue) = pixel(bitmap, x: x, y: margin + slot.height - 4)
      #expect(red > 200 && green < 80 && blue < 80, "the card still paints its own content")
      // Nothing of the first card's rows shows inside its neighbour.
      let (nr, ng, nb) = pixel(bitmap, x: x, y: gapTop + gap + slot.height / 2)
      #expect(!(nr > 200 && ng < 80 && nb < 80), "paint over the neighbour")
    }
  }
#endif
