#if os(macOS)
  import AppKit
  import SwiftUI
  import Testing

  @testable import SoyehtClient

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
    let bitmap = try #require(
      PaneInteriorRendering.bitmap(row, size: CGSize(width: 560, height: 120)))
    let pixels = PaneInteriorRendering.histogram(bitmap)
    #expect(PaneInteriorRendering.share(of: theme.palette.ink, in: pixels) > 0, "\(theme)")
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
