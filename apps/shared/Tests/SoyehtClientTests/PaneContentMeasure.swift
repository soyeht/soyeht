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
#endif
