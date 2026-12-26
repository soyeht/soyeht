#if os(macOS)
  import AppKit
  import SwiftUI

  /// Measures what a view reports for a proposed size, by laying it out in a window: the size a
  /// stack reports when its rows together need more than it was offered is the size its card
  /// would have grown to.
  @MainActor enum PaneContentMeasure {
    private final class Reported { var size = CGSize.zero }

    private struct Probe: Layout {
      let proposed: CGSize
      let unbounded: Bool
      let reported: Reported

      func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        proposal.replacingUnspecifiedDimensions(by: proposed)
      }

      func placeSubviews(
        in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
      ) {
        guard let view = subviews.first else { return }
        let size = view.sizeThatFits(
          ProposedViewSize(width: proposed.width, height: unbounded ? nil : proposed.height))
        MainActor.assumeIsolated { reported.size = size }
        view.place(at: bounds.origin, proposal: ProposedViewSize(proposed))
      }
    }

    /// The size `view` reports when it is offered `proposed`, or as tall as it likes when
    /// `unbounded`.
    static func reportedSize(
      of view: some View, proposed: CGSize, unbounded: Bool = false
    ) -> CGSize {
      PaneInteriorRendering.registerFonts()
      let reported = Reported()
      let host = NSHostingView(
        rootView: Probe(proposed: proposed, unbounded: unbounded, reported: reported) { view }
          .frame(width: proposed.width, height: proposed.height))
      host.frame = CGRect(origin: .zero, size: proposed)
      let window = NSWindow(
        contentRect: host.frame, styleMask: .borderless, backing: .buffered, defer: false)
      window.contentView = host
      for _ in 0..<4 {
        host.layoutSubtreeIfNeeded()
        RunLoop.current.run(until: Date().addingTimeInterval(0.05))
      }
      return reported.size
    }
  }

  extension PaneContentMeasure {
    /// Solid blocks of one colour in a rendered view, as rectangles in points with the origin at
    /// the top left. A button filled with a colour no other part of the pane uses is found by it,
    /// and a button cut by a clip or a scroll view is found smaller than it is whole. Layout is
    /// settled after one turn of the run loop (the same blocks were found after one and after six
    /// in every state of the floor tests), so it waits two, not six: these tests draw a pane a
    /// hundred times, on the main actor that every other test of the suite shares.
    static func blocks(
      of view: some View, size: CGSize, color: (Int, Int, Int), minimum: CGSize
    ) -> [CGRect] {
      guard let bitmap = PaneInteriorRendering.bitmap(view, size: size, turns: 2) else { return [] }
      return blocks(in: bitmap, color: color, minimum: minimum)
    }

    /// The same in a drawing already made.
    static func blocks(
      in bitmap: NSBitmapImageRep, color: (Int, Int, Int), minimum: CGSize
    ) -> [CGRect] {
      guard let data = bitmap.bitmapData else { return [] }
      let width = bitmap.pixelsWide
      let height = bitmap.pixelsHigh
      let step = bitmap.bitsPerPixel / 8
      let rowBytes = bitmap.bytesPerRow
      // One flag for each pixel, set first so the walk below reads bytes and no closure. A scan of
      // the whole bitmap for each of the 100 renders of the floor tests held the main actor.
      var inside = [Bool](repeating: false, count: width * height)
      for y in 0..<height {
        let row = data + y * rowBytes
        for x in 0..<width {
          let p = row + x * step
          inside[y * width + x] =
            abs(Int(p[0]) - color.0) < 8 && abs(Int(p[1]) - color.1) < 8
            && abs(Int(p[2]) - color.2) < 8
        }
      }
      let scale = CGFloat(width) / bitmap.size.width
      var found: [CGRect] = []
      var stack: [Int] = []
      func visit(_ index: Int) {
        guard inside[index] else { return }
        inside[index] = false
        stack.append(index)
      }
      for start in 0..<(width * height) where inside[start] {
        visit(start)
        var (minX, maxX, minY, maxY) = (width, 0, height, 0)
        while let at = stack.popLast() {
          let (cx, cy) = (at % width, at / width)
          minX = min(minX, cx)
          maxX = max(maxX, cx)
          minY = min(minY, cy)
          maxY = max(maxY, cy)
          if cx + 1 < width { visit(at + 1) }
          if cx > 0 { visit(at - 1) }
          if cy + 1 < height { visit(at + width) }
          if cy > 0 { visit(at - width) }
        }
        let rect = CGRect(
          x: CGFloat(minX) / scale, y: CGFloat(minY) / scale,
          width: CGFloat(maxX - minX + 1) / scale, height: CGFloat(maxY - minY + 1) / scale)
        if rect.width >= minimum.width && rect.height >= minimum.height { found.append(rect) }
      }
      return found
    }
  }
#endif
