import Foundation

/// How wide the line-number gutter is. The cases are `contracts/vectors/editor.json`, which the
/// desktop client passes as well (`soyeht_client::editor::gutter`).
///
/// The width follows the digits of the file's last line number, so that no number is clipped: a
/// number is `digits * digitWidth` wide, with the text inset on both sides, and the gutter is
/// never narrower than its minimum (the `gutterWidth` token).
public enum EditorGutter {
  /// The decimal digits of the last line number of a file of `lineCount` lines; an empty file
  /// has one.
  static func digits(_ lineCount: UInt32) -> Int {
    String(max(lineCount, 1)).count
  }

  /// The width of the gutter in points, where a digit is `digitWidth` wide as the font was
  /// measured.
  public static func width(
    lineCount: UInt32, digitWidth: Double,
    minimum: Double = PaneLayoutContentMetrics.editorGutterWidth,
    inset: Double = PaneLayoutContentMetrics.editorTextInset
  ) -> Double {
    max(minimum, (Double(digits(lineCount)) * digitWidth).rounded(.up) + 2 * inset)
  }
}

#if os(macOS)
  import AppKit

  extension EditorGutter {
    /// How far below its top a line of code has its baseline: what TextKit does with the fixed
    /// line height of `EditorTextLayout.paragraphStyle`, asked of TextKit itself. The gutter
    /// puts each number on it; a smaller font placed by its own top sat above its line.
    @MainActor public static func baseline(font: NSFont, lineHeight: CGFloat) -> CGFloat {
      let paragraph = EditorTextLayout.paragraphStyle(
        lineHeight: lineHeight, characterWidth: 0, wraps: false)
      let storage = NSTextStorage(
        string: "0", attributes: [.font: font, .paragraphStyle: paragraph])
      let manager = NSLayoutManager()
      let container = NSTextContainer()
      manager.addTextContainer(container)
      storage.addLayoutManager(manager)
      manager.ensureLayout(for: container)
      return manager.location(forGlyphAt: 0).y
    }

    /// Draws a line number that ends at `trailing` and stands on `baseline`.
    public static func drawNumber(
      _ number: String, trailing: CGFloat, baseline: CGFloat,
      attributes: [NSAttributedString.Key: Any]
    ) {
      let text = number as NSString
      let width = text.size(withAttributes: attributes).width
      // Without `usesLineFragmentOrigin` the rectangle's origin is the baseline's.
      text.draw(
        with: NSRect(x: trailing - width, y: baseline, width: width, height: 0), options: [],
        attributes: attributes, context: nil)
    }
  }
#endif
