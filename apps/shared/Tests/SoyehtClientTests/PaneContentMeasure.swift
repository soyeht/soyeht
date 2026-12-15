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
    /// and a button cut by a clip or a scroll view is found smaller than it is whole.
    static func blocks(
      of view: some View, size: CGSize, color: (Int, Int, Int), minimum: CGSize
    ) -> [CGRect] {
      guard let bitmap = PaneInteriorRendering.bitmap(view, size: size),
        let data = bitmap.bitmapData
      else { return [] }
      let width = bitmap.pixelsWide
      let height = bitmap.pixelsHigh
      let step = bitmap.bitsPerPixel / 8
      func matches(_ x: Int, _ y: Int) -> Bool {
        let p = data + y * bitmap.bytesPerRow + x * step
        return abs(Int(p[0]) - color.0) < 8 && abs(Int(p[1]) - color.1) < 8
          && abs(Int(p[2]) - color.2) < 8
      }
      let scale = CGFloat(width) / size.width
      var seen = [Bool](repeating: false, count: width * height)
      var found: [CGRect] = []
      for y in 0..<height {
        for x in 0..<width where !seen[y * width + x] && matches(x, y) {
          var stack = [(x, y)]
          seen[y * width + x] = true
          var (minX, maxX, minY, maxY) = (x, x, y, y)
          while let (cx, cy) = stack.popLast() {
            minX = min(minX, cx)
            maxX = max(maxX, cx)
            minY = min(minY, cy)
            maxY = max(maxY, cy)
            for (nx, ny) in [(cx + 1, cy), (cx - 1, cy), (cx, cy + 1), (cx, cy - 1)]
            where nx >= 0 && ny >= 0 && nx < width && ny < height && !seen[ny * width + nx]
              && matches(nx, ny)
            {
              seen[ny * width + nx] = true
              stack.append((nx, ny))
            }
          }
          let rect = CGRect(
            x: CGFloat(minX) / scale, y: CGFloat(minY) / scale,
            width: CGFloat(maxX - minX + 1) / scale, height: CGFloat(maxY - minY + 1) / scale)
          if rect.width >= minimum.width && rect.height >= minimum.height { found.append(rect) }
        }
      }
      return found
    }
  }
#endif
