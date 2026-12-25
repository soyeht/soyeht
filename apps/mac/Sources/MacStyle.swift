import AppKit
import CoreText
import SoyehtClient
import SoyehtProtocol
import SwiftUI

extension LocalizedStringKey.StringInterpolation {
  mutating func appendInterpolation<Value: BinaryInteger>(identifier value: Value) {
    appendInterpolation(String(value))
  }

  mutating func appendInterpolation(identifier value: String) {
    appendInterpolation(value)
  }
}

@MainActor enum MacTheme {
  static var canvas: Color { SoyehtThemeColors.canvas }
  /// The window and its chrome: the deeper ground the panes (`face`) stand on (ADR 0189).
  static var window: Color { SoyehtThemeColors.window }
  /// The groove of a gauge or a segmented control on the window, where `well` would vanish.
  static var track: Color { SoyehtThemeColors.track }
  static var face: Color { SoyehtThemeColors.face }
  static var well: Color { SoyehtThemeColors.well }
  static var hover: Color { SoyehtThemeColors.hover }
  static var border: Color { SoyehtThemeColors.border }
  static var ink: Color { SoyehtThemeColors.ink }
  static var secondary: Color { SoyehtThemeColors.secondary }
  static var muted: Color { SoyehtThemeColors.muted }
  static var accent: Color { SoyehtThemeColors.accent }
  static var onAccent: Color { SoyehtThemeColors.onAccent }
  static var shadowDark: Color { SoyehtThemeColors.shadowDark }
  static var shadowLight: Color { SoyehtThemeColors.shadowLight }
  static var wellShadow: Color { SoyehtThemeColors.wellShadow }
  static var wellRim: Color { SoyehtThemeColors.wellRim }
  static var wellLip: Color? { SoyehtThemeColors.wellLip }
  static var selection: Color { SoyehtThemeColors.selection }
  static var success: Color { SoyehtThemeColors.success }
  static var warning: Color { SoyehtThemeColors.warning }
  static var danger: Color { SoyehtThemeColors.danger }
  static var syntaxType: Color { SoyehtThemeColors.syntaxType }
  static var diffAdded: Color { SoyehtThemeColors.diffAdded }
  static var presentationLetterbox: Color { SoyehtThemeColors.presentationLetterbox }
  static var urgent: Color { danger }
  static var agentRose: Color { SoyehtThemeColors.agentRose }
  static var agentBlue: Color { SoyehtThemeColors.agentBlue }
  static var agentGreen: Color { SoyehtThemeColors.agentGreen }
  static var agentSand: Color { SoyehtThemeColors.agentSand }

  enum Radius {
    static let compact: CGFloat = DesignTokens.Radius.compact
    static let control: CGFloat = DesignTokens.Radius.control
    static let card: CGFloat = DesignTokens.Radius.card
    static let pill: CGFloat = DesignTokens.Radius.pill
  }

  enum Space {
    static let x1: CGFloat = DesignTokens.Space.x1
    static let x2: CGFloat = DesignTokens.Space.x2
    static let x3: CGFloat = DesignTokens.Space.x3
    static let x4: CGFloat = DesignTokens.Space.x4
    static let x5: CGFloat = DesignTokens.Space.x5
    static let x6: CGFloat = DesignTokens.Space.x6
    static let x7: CGFloat = DesignTokens.Space.x7
    static let x8: CGFloat = DesignTokens.Space.x8
    static let x9: CGFloat = DesignTokens.Space.x9
    static let x10: CGFloat = DesignTokens.Space.x10
    static let x12: CGFloat = DesignTokens.Space.x12
    static let x14: CGFloat = DesignTokens.Space.x14
    static let x16: CGFloat = DesignTokens.Space.x16
    static let x18: CGFloat = DesignTokens.Space.x18
    static let x20: CGFloat = DesignTokens.Space.x20
    static let x22: CGFloat = DesignTokens.Space.x22
    static let x24: CGFloat = DesignTokens.Space.x24
  }

  enum TypeScale {
    static let micro: CGFloat = DesignTokens.TypeScale.micro
    static let small: CGFloat = DesignTokens.TypeScale.small
    static let control: CGFloat = DesignTokens.TypeScale.control
    static let caption: CGFloat = DesignTokens.TypeScale.caption
    static let label: CGFloat = DesignTokens.TypeScale.label
    static let body: CGFloat = DesignTokens.TypeScale.body
    static let subheading: CGFloat = DesignTokens.TypeScale.subheading
    static let heading: CGFloat = DesignTokens.TypeScale.heading
    static let title: CGFloat = DesignTokens.TypeScale.title
  }

  struct Elevation: Sendable {
    let lightOffset: CGFloat
    let lightBlur: CGFloat
    let darkOffset: CGFloat
    let darkBlur: CGFloat

    init(offset: CGFloat, blur: CGFloat) {
      lightOffset = offset
      lightBlur = blur
      darkOffset = offset
      darkBlur = blur
    }

    init(lightOffset: CGFloat, lightBlur: CGFloat, darkOffset: CGFloat, darkBlur: CGFloat) {
      self.lightOffset = lightOffset
      self.lightBlur = lightBlur
      self.darkOffset = darkOffset
      self.darkBlur = darkBlur
    }

    init(_ token: DesignTokens.Elevation) {
      self.init(
        lightOffset: token.lightOffset, lightBlur: token.lightBlur,
        darkOffset: token.darkOffset, darkBlur: token.darkBlur)
    }

    static let chip = Elevation(DesignTokens.Elevation.chip)
    static let toggle = Elevation(DesignTokens.Elevation.toggle)
    static let taskCard = Elevation(DesignTokens.Elevation.taskCard)
    static let action = Elevation(DesignTokens.Elevation.action)
    static let card = Elevation(DesignTokens.Elevation.card)
    static let pill = Elevation(DesignTokens.Elevation.pill)
    static let panel = Elevation(DesignTokens.Elevation.panel)
    static let balloon = Elevation(DesignTokens.Elevation.balloon)
    /// The active rail item: with the pane shell, the only raised surface of the window chrome.
    static let rail = Elevation(DesignTokens.Elevation.rail)
    /// No shadow: the plate of a flat chrome control, passed where the design is flat.
    static let flat = Elevation(DesignTokens.Elevation.flat)

    var isFlat: Bool { lightOffset == 0 && lightBlur == 0 && darkOffset == 0 && darkBlur == 0 }
  }

  /// The bundled families, named once.
  static let chromeFamily = DesignTokens.Fonts.chrome
  static let monoFamily = PaneInteriorFont.monoFamily
  static let screenplayFamily = DesignTokens.Fonts.screenplay

  static func chrome(_ size: CGFloat, weight: Font.Weight = .regular) -> Font {
    .custom(chromeFamily, size: size).weight(weight)
  }

  static func mono(_ size: CGFloat, weight: Font.Weight = .regular) -> Font {
    .custom(monoFamily, size: size).weight(weight)
  }

  /// Inter, the interface face of the approved pane interior.
  static func ui(_ size: CGFloat, weight: Font.Weight = .regular) -> Font {
    PaneInteriorFont.ui(size, weight: weight)
  }

  static func screenplay(_ size: CGFloat, weight: Font.Weight = .regular) -> Font {
    .custom(screenplayFamily, size: size).weight(weight)
  }

  static func prose(
    _ family: WritingFont, _ size: CGFloat, weight: Font.Weight = .regular
  ) -> Font {
    .custom(proseFamily(family), size: size).weight(weight)
  }

  static func proseNSFont(_ family: WritingFont, _ size: CGFloat, bold: Bool = false) -> NSFont {
    let base = NSFont(name: proseFamily(family), size: size) ?? NSFont.systemFont(ofSize: size)
    return bold ? NSFontManager.shared.convert(base, toHaveTrait: .boldFontMask) : base
  }

  static func monoNSFont(_ size: CGFloat, bold: Bool = false) -> NSFont {
    let base =
      NSFont(name: monoFamily, size: size)
      ?? NSFont.monospacedSystemFont(ofSize: size, weight: .regular)
    return bold ? NSFontManager.shared.convert(base, toHaveTrait: .boldFontMask) : base
  }

  static func screenplayNSFont(_ size: CGFloat, bold: Bool = false) -> NSFont {
    let base = NSFont(name: screenplayFamily, size: size) ?? monoNSFont(size)
    return bold ? NSFontManager.shared.convert(base, toHaveTrait: .boldFontMask) : base
  }

  private static func proseFamily(_ family: WritingFont) -> String {
    switch family {
    case .reading_serif: DesignTokens.Fonts.reading
    case .classic_serif: DesignTokens.Fonts.classicSerif
    case .sans: chromeFamily
    }
  }

  static func registerFonts() {
    let fonts = Bundle.main.urls(forResourcesWithExtension: "ttf", subdirectory: "Fonts") ?? []
    for font in fonts {
      _ = CTFontManagerRegisterFontsForURL(font as CFURL, .process, nil)
    }
  }

  static var agentConversation: AgentConversationStyle {
    .pane(SoyehtThemeColorSet(palette: SoyehtThemeColors.palette))
  }
}

private struct NeoRaised: ViewModifier {
  let radius: CGFloat
  let elevation: MacTheme.Elevation

  func body(content: Content) -> some View {
    if elevation.isFlat {
      content.background(
        RoundedRectangle(cornerRadius: radius, style: .continuous).fill(MacTheme.face))
    } else {
      raised(content)
    }
  }

  private func raised(_ content: Content) -> some View {
    content.background {
      RoundedRectangle(cornerRadius: radius, style: .continuous)
        .fill(MacTheme.face)
        .compositingGroup()
        .shadow(
          color: MacTheme.shadowLight, radius: elevation.lightBlur / 2,
          x: -elevation.lightOffset, y: -elevation.lightOffset
        )
        .shadow(
          color: MacTheme.shadowDark, radius: elevation.darkBlur / 2,
          x: elevation.darkOffset, y: elevation.darkOffset)
    }
  }
}

/// Configures the SwiftUI `ScrollView` that owns the marked content. AppKit otherwise
/// follows the machine-wide scrollbar preference, which can reintroduce the legacy
/// permanent scroller inside writing panes.
private struct EnclosingOverlayScrollerStyle: NSViewRepresentable {
  func makeNSView(context: Context) -> NSView {
    let marker = NSView(frame: .zero)
    configure(marker)
    return marker
  }

  func updateNSView(_ marker: NSView, context: Context) { configure(marker) }

  private func configure(_ marker: NSView) {
    DispatchQueue.main.async { [weak marker] in
      var current: NSView? = marker
      var configured = Set<ObjectIdentifier>()
      while let view = current {
        if let scrollView = view as? NSScrollView ?? view.enclosingScrollView {
          let identity = ObjectIdentifier(scrollView)
          if configured.insert(identity).inserted {
            OverlayScrollers.apply(to: scrollView)
          }
          // Writing panes can place an AppKit text scroll view inside the SwiftUI
          // overflow scroll view. Continue above the nearest owner so both adopt
          // the same non-persistent overlay policy.
          current = scrollView.superview
        } else {
          current = view.superview
        }
      }
    }
  }
}

/// Removes the horizontal indicator from the nearest owner while preserving gesture
/// scrolling. Attach this to content inside a compact horizontal `ScrollView`.
private struct EnclosingHorizontalScrollerHider: NSViewRepresentable {
  func makeNSView(context: Context) -> NSView {
    let marker = NSView(frame: .zero)
    configure(marker)
    return marker
  }

  func updateNSView(_ marker: NSView, context: Context) { configure(marker) }

  private func configure(_ marker: NSView) {
    DispatchQueue.main.async { [weak marker] in
      marker?.enclosingScrollView?.hasHorizontalScroller = false
    }
  }
}

private struct NeoWell: ViewModifier {
  let radius: CGFloat
  let depth: CGFloat

  func body(content: Content) -> some View {
    content.background {
      RoundedRectangle(cornerRadius: radius, style: .continuous)
        .fill(
          MacTheme.well
            .shadow(.inner(color: MacTheme.wellShadow, radius: depth, x: depth, y: depth))
            .shadow(.inner(color: MacTheme.wellRim, radius: depth, x: -depth, y: -depth))
        )
        .overlay {
          if let lip = MacTheme.wellLip {
            RoundedRectangle(cornerRadius: radius, style: .continuous)
              .strokeBorder(lip, lineWidth: 1)
          }
        }
    }
  }
}

private struct NeoAccentGlow: ViewModifier {
  let radius: CGFloat

  func body(content: Content) -> some View {
    content.background {
      RoundedRectangle(cornerRadius: radius, style: .continuous)
        .fill(MacTheme.accent)
        .shadow(color: MacTheme.accent.opacity(0.35), radius: 5, x: 4.8, y: 4.8)
        .shadow(color: MacTheme.shadowLight, radius: 3, x: -3, y: -3)
    }
  }
}

private struct MacSheetAvailableSizeKey: EnvironmentKey {
  static let defaultValue: PaneLayoutSize? = nil
}

extension EnvironmentValues {
  var macSheetAvailableSize: PaneLayoutSize? {
    get { self[MacSheetAvailableSizeKey.self] }
    set { self[MacSheetAvailableSizeKey.self] = newValue }
  }
}

struct MacSheetSurface<SheetContent: View>: View {
  @Environment(\.macSheetAvailableSize) private var availableSize
  @State private var windowAvailableSize: PaneLayoutSize?
  let kind: MacSheetKind
  @ViewBuilder let content: (MacSheetLayoutPlan) -> SheetContent

  var body: some View {
    // The first frame, before the window's size has been read, is already cut to the window the
    // sheet hangs from: a sheet that starts taller than its parent makes AppKit move the parent.
    let plan = MacSheetLayoutPolicy().plan(
      for: kind, available: windowAvailableSize ?? availableSize ?? Self.parentWindowSize)
    content(plan).frame(
      width: CGFloat(plan.width),
      height: plan.height.map { CGFloat($0) }
    )
    .background {
      MacSheetWindowSizeReader { size in
        let measured = PaneLayoutSize(width: size.width, height: size.height)
        if measured != windowAvailableSize { windowAvailableSize = measured }
      }
      .frame(width: 0, height: 0)
    }
  }
}

extension MacSheetSurface {
  /// What the window a sheet hangs from offers it, read when the sheet is made.
  fileprivate static var parentWindowSize: PaneLayoutSize? {
    guard let window = NSApp.mainWindow ?? NSApp.keyWindow else { return nil }
    let size = window.contentLayoutRect.size
    return PaneLayoutSize(width: size.width, height: size.height)
  }
}

private struct MacSheetSurfaceModifier: ViewModifier {
  let kind: MacSheetKind

  func body(content: Content) -> some View {
    // A system sheet frames the window and casts its shadow; the sheet draws the `face` (ADR 0191).
    MacSheetSurface(kind: kind) { _ in content }.background(MacTheme.face)
  }
}

private struct MacSheetWindowSizeReader: NSViewRepresentable {
  let update: (CGSize) -> Void

  func makeNSView(context: Context) -> NSView {
    let view = NSView(frame: .zero)
    measure(view)
    return view
  }

  func updateNSView(_ view: NSView, context: Context) {
    measure(view)
  }

  private func measure(_ view: NSView) {
    DispatchQueue.main.async { [weak view] in
      guard let window = view?.window else { return }
      update((window.sheetParent ?? window).contentLayoutRect.size)
    }
  }
}

extension View {
  func forceEnclosingOverlayScrollers() -> some View {
    background { EnclosingOverlayScrollerStyle().frame(width: 0, height: 0) }
  }

  func hideEnclosingHorizontalScroller() -> some View {
    background { EnclosingHorizontalScrollerHider().frame(width: 0, height: 0) }
  }

  func neoRaised(
    radius: CGFloat = MacTheme.Radius.card,
    elevation: MacTheme.Elevation = .card
  ) -> some View {
    modifier(NeoRaised(radius: radius, elevation: elevation))
  }

  func neoWell(radius: CGFloat = MacTheme.Radius.control, depth: CGFloat = 3) -> some View {
    modifier(NeoWell(radius: radius, depth: depth))
  }

  func neoAccent(radius: CGFloat = MacTheme.Radius.control) -> some View {
    modifier(NeoAccentGlow(radius: radius))
  }

  /// A section header of a floating surface: sentence case in `secondary`, never capitals.
  func pickerHeading() -> some View {
    font(MacTheme.ui(MacTheme.TypeScale.small, weight: .semibold))
      .foregroundStyle(MacTheme.secondary)
  }

  /// Takes the view out of the keyboard focus order.
  @ViewBuilder func skippingKeyboardFocus(_ skips: Bool) -> some View {
    if skips {
      focusable(false)
    } else {
      self
    }
  }

  func macSheetSurface(_ kind: MacSheetKind) -> some View {
    modifier(MacSheetSurfaceModifier(kind: kind))
  }
}

/// The close control of a sheet, at the trailing edge of its title.
struct SheetCloseButton: View {
  let action: () -> Void

  var body: some View {
    Button(action: action) { Image(systemName: "xmark").contentShape(Rectangle()) }
      .buttonStyle(.plain)
      .foregroundStyle(MacTheme.secondary)
      .help("Close")
      .accessibilityLabel("Close")
  }
}

struct NeoPillButtonStyle: ButtonStyle {
  var accent = false
  var elevation = MacTheme.Elevation.pill

  @ViewBuilder
  func makeBody(configuration: Configuration) -> some View {
    if accent {
      configuration.label
        .font(MacTheme.chrome(MacTheme.TypeScale.control, weight: .bold))
        .foregroundStyle(MacTheme.onAccent)
        .padding(.horizontal, MacTheme.Space.x14)
        .padding(.vertical, MacTheme.Space.x8)
        .opacity(configuration.isPressed ? 0.78 : 1)
        .neoAccent(radius: MacTheme.Radius.pill)
    } else {
      configuration.label
        .font(MacTheme.chrome(MacTheme.TypeScale.control, weight: .semibold))
        .foregroundStyle(MacTheme.ink)
        .padding(.horizontal, MacTheme.Space.x14)
        .padding(.vertical, MacTheme.Space.x8)
        .opacity(configuration.isPressed ? 0.78 : 1)
        .neoRaised(radius: MacTheme.Radius.pill, elevation: elevation)
    }
  }
}
