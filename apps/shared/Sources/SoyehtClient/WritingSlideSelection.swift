import SoyehtProtocol

/// Which slide a line of a presentation's source belongs to. `contracts/vectors/presentation.json`
/// holds the cases, which the desktop client passes as well.
public enum WritingSlideSelection {
  /// The slide whose lines hold `line`. The engine's `endLine` is the line after the slide's last
  /// one, and it counts as the slide's own: the caret at the end of a slide is still on it.
  public static func index(containing line: UInt32, in slides: [WritingSlide]) -> UInt32? {
    slides.first { line >= $0.startLine && line <= $0.endLine }?.index
  }

  /// The slide selected for `line`, clamping to the last slide (or `0` when empty) when `line`
  /// lies past the parsed slides.
  public static func selectedIndex(containing line: UInt32, in slides: [WritingSlide]) -> UInt32 {
    index(containing: line, in: slides) ?? slides.last?.index ?? 0
  }

  /// Keeps the chosen slide index when slides are added or removed elsewhere (or when the view
  /// appears again), falling back to the nearest valid slide index (or `0` when empty).
  public static func reconciled(_ current: UInt32, in slides: [WritingSlide]) -> UInt32 {
    guard !slides.isEmpty else { return 0 }
    if slides.contains(where: { $0.index == current }) { return current }
    return slides.min {
      abs(Int64($0.index) - Int64(current)) < abs(Int64($1.index) - Int64(current))
    }?.index ?? slides[0].index
  }
}
