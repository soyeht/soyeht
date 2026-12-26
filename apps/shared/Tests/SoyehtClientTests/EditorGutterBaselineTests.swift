#if os(macOS)
  import AppKit
  import Testing

  @testable import SoyehtClient

  private let lineHeight: CGFloat = 20

  /// A line number's baseline is its line's, however far down the file the line is: nothing
  /// adds up from line to line.
  @MainActor @Test func aLineStandsOnTheSameBaselineAtTheTopAndFarDown() throws {
    let font = NSFont.monospacedSystemFont(ofSize: 13, weight: .regular)
    let textView = NSTextView(usingTextLayoutManager: false)
    EditorTextLayout.configure(textView)
    let paragraph = EditorTextLayout.paragraphStyle(
      lineHeight: lineHeight, characterWidth: 8, wraps: false)
    textView.textStorage?.setAttributedString(
      NSAttributedString(
        string: String(repeating: "0\n", count: 20_000),
        attributes: [.font: font, .paragraphStyle: paragraph]))
    let layout = try #require(textView.layoutManager)
    let baseline = EditorGutter.baseline(font: font, lineHeight: lineHeight)
    #expect(baseline > lineHeight / 2 && baseline < lineHeight)
    for line in [1, 10_000, 20_000] {
      let glyph = layout.glyphIndexForCharacter(at: (line - 1) * 2)
      let top = layout.lineFragmentRect(forGlyphAt: glyph, effectiveRange: nil).minY
      // Where the gutter counts the line's top to be.
      #expect(top == CGFloat(line - 1) * lineHeight, "line \(line)")
      #expect(layout.location(forGlyphAt: glyph).y == baseline, "line \(line)")
    }
  }

  /// The number is drawn standing on the baseline it is given, though its font is smaller.
  @Test func aLineNumberIsDrawnOnItsBaseline() throws {
    let bitmap = try #require(
      NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: 60, pixelsHigh: 40, bitsPerSample: 8,
        samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB,
        bytesPerRow: 0, bitsPerPixel: 0))
    let context = try #require(NSGraphicsContext(bitmapImageRep: bitmap)).cgContext
    context.translateBy(x: 0, y: 40)
    context.scaleBy(x: 1, y: -1)
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(cgContext: context, flipped: true)
    EditorGutter.drawNumber(
      "1000", trailing: 58, baseline: 24,
      attributes: [
        .font: NSFont.monospacedSystemFont(ofSize: 11, weight: .regular),
        .foregroundColor: NSColor.black,
      ])
    NSGraphicsContext.restoreGraphicsState()
    let inked = (0..<40).filter { row in
      (0..<60).contains { (bitmap.colorAt(x: $0, y: row)?.alphaComponent ?? 0) > 0.5 }
    }
    // Digits have no descender: their last row is the one above the baseline.
    let lowest = try #require(inked.last)
    #expect((23...24).contains(lowest), "lowest inked row \(lowest)")
  }
#endif
