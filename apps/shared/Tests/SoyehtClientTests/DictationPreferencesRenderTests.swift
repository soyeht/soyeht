#if os(macOS)
  import AppKit
  import SwiftUI
  import Testing

  @testable import SoyehtClient
  @testable import SoyehtTheme

  @MainActor private final class SilentRecognizer: SpeechRecognizing {
    func authorize() async -> DictationAuthorization { .authorized }
    func start(
      _ options: SpeechSessionOptions, onEvent: @escaping @MainActor (SpeechEvent) -> Void
    ) throws {}
    func finish() {}
    func cancel() {}
  }

  /// Preferences > Dictation draws flat in the palette, with no white pixel, whatever the
  /// catalogue holds: one engine that needs an install, one that cannot run here, and Apple's.
  @MainActor @Test(arguments: [TerminalColorTheme.neoMilk, .neoDeepHarbor])
  func dictationPreferencesRenderFlatInThePalette(theme: TerminalColorTheme) throws {
    PaneInteriorRendering.registerFonts()
    let download = DictationModelInfo(
      sizeDescription: "about 642 MB", licenseName: "Test licence",
      licenseURL: URL(string: "https://example.com/licence"), install: { _ in },
      isInstalled: { false }, remove: {})
    let big = DictationEngine(
      id: "big", name: "Big engine", badge: "Big", summary: "Needs a download.",
      platforms: [.mac], languages: [.system, .automatic], usesVocabulary: true, model: download,
      make: { SilentRecognizer() })
    let phone = DictationEngine(
      id: "phone", name: "Phone engine", badge: "Phone", summary: "Phones only.",
      platforms: [.iPhone], languages: [.system], make: { SilentRecognizer() })
    let defaults = scratchDefaults("dictation-render")
    let store = DictationEngineStore(
      registry: DictationEngineRegistry(fallback: .apple, others: [big, phone]),
      defaults: defaults, platform: .mac)
    // The shortcut found only Apple installed: Preferences opens at the install step.
    store.cycle()
    store.vocabulary.add("Soyeht")

    let style = AgentConversationStyle.pane(SoyehtThemeColorSet(palette: theme.palette))
    let view = DictationPreferencesView(store: store, style: style)
      .padding(PaneInteriorMetrics.cardPadding)
      .frame(width: 600, height: 620, alignment: .topLeading)
      .background(style.face)
    let bitmap = try #require(
      PaneInteriorRendering.bitmap(view, size: CGSize(width: 600, height: 620)))
    let pixels = PaneInteriorRendering.histogram(bitmap)
    #expect(PaneInteriorRendering.share(of: "#FFFFFF", in: pixels) == 0, "\(theme)")
    #expect(PaneInteriorRendering.share(of: theme.palette.canvas, in: pixels) > 0.1, "\(theme)")
    #expect(PaneInteriorRendering.share(of: theme.palette.ink, in: pixels) > 0, "\(theme)")
    if let directory = ProcessInfo.processInfo.environment["SOYEHT_DESIGN_SHOTS_DIR"] {
      let url = URL(fileURLWithPath: directory)
        .appendingPathComponent("dictation-preferences-\(theme.rawValue).png")
      try bitmap.representation(using: .png, properties: [:])?.write(to: url)
    }
  }

  /// How far the pixel nearest to `ink` got from `face`, 1 being `ink` itself. Only pixels on
  /// the line between the two count.
  private func reach(toward ink: String, from face: String, in pixels: [UInt32: Int]) -> Double {
    guard let ink = ThemeHexColorMath.rgb8(ink), let face = ThemeHexColorMath.rgb8(face)
    else { return 0 }
    let base = [Double(face.0), Double(face.1), Double(face.2)]
    let line = zip([Double(ink.0), Double(ink.1), Double(ink.2)], base).map { $0 - $1 }
    let squared = line.reduce(0) { $0 + $1 * $1 }
    return pixels.keys.reduce(0) { best, key in
      let channels = [key >> 16 & 0xFF, key >> 8 & 0xFF, key & 0xFF].map(Double.init)
      let offset = zip(channels, base).map { $0 - $1 }
      let along = zip(offset, line).reduce(0) { $0 + $1.0 * $1.1 } / squared
      let aside = zip(offset, line).reduce(0) { $0 + abs($1.0 - along * $1.1) }
      return along <= 1.02 && aside <= 8 ? max(best, along) : best
    }
  }

  /// An engine that cannot be chosen is read like any other, because its words say why: the
  /// name draws in full `ink`. Faded, as it was, it was under 2:1 on the light palettes.
  @MainActor @Test(arguments: [TerminalColorTheme.neoMilk, .neoSunriseGold])
  func anEngineThatCannotBeChosenKeepsItsWordsUnfaded(theme: TerminalColorTheme) throws {
    PaneInteriorRendering.registerFonts()
    let phone = DictationEngine(
      id: "phone", name: "Phone engine", badge: "Phone", summary: "Phones only.",
      platforms: [.iPhone], languages: [.system], make: { SilentRecognizer() })
    let store = DictationEngineStore(
      registry: DictationEngineRegistry(fallback: .apple, others: [phone]),
      defaults: scratchDefaults("dictation-unfaded"), platform: .mac)
    let choice = try #require(store.choices.first { $0.id == "phone" })
    #expect(!choice.isSelectable)
    let style = AgentConversationStyle.pane(SoyehtThemeColorSet(palette: theme.palette))
    let row = DictationEngineRow(
      choice: choice, style: style,
      actions: .init(select: {}, install: {}, remove: {}, cancel: {}))
    func reached(_ view: some View) throws -> Double {
      // On the face rather than on nothing, which would read as darker than any ink.
      let bitmap = try #require(
        PaneInteriorRendering.bitmap(
          view.background(style.face), size: CGSize(width: 560, height: 120)))
      return reach(
        toward: theme.palette.ink, from: theme.palette.face,
        in: PaneInteriorRendering.histogram(bitmap))
    }
    // A thin stem need not cover a whole pixel, so the darkest pixels of words in `ink` fall
    // a few parts in a hundred short of it. `secondary` words stop well before, as faded ones do.
    #expect(try reached(row) > 0.85, "\(theme)")
    let secondary = Text(choice.engine.name).font(style.bodyFont).foregroundStyle(style.secondary)
    #expect(try reached(secondary) < 0.85, "\(theme)")
  }

  /// The mic's failure bubble wraps a long reason instead of cutting it: it grows by whole
  /// lines at a fixed width, so the popover that sizes itself from it shows every word.
  @MainActor @Test func micFailureBubbleWrapsALongReasonAtAFixedWidth() {
    PaneInteriorRendering.registerFonts()
    let palette = TerminalColorTheme.neoMilk.palette
    let style = AgentConversationStyle.pane(SoyehtThemeColorSet(palette: palette))
    func fitting(_ message: String) -> CGSize {
      NSHostingView(rootView: AgentDictationFailureBubble(message: message, style: style))
        .fittingSize
    }
    let short = fitting("No microphone.")
    let long = fitting(
      "Microphone access is off for Soyeht. Open System Settings, choose Privacy and Security, "
        + "then Microphone, and turn Soyeht on before you dictate again.")
    let padding = PaneInteriorMetrics.cardPadding * 2
    #expect(short.width == AgentDictationFailureBubble.width + padding)
    #expect(long.width == short.width)
    // One line of 12 pt text is under 20 pt tall; the long reason needs at least three.
    #expect(short.height - padding < 20)
    #expect(long.height - padding > 40)
  }
#endif
