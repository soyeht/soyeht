import AppKit
import CoreText
import SoyehtClient
import SoyehtProtocol

@MainActor enum MacPaneLayoutMetrics {
  /// Named from the smallest width and height exercised by the accepted floor report.
  static let minimumExercisedViewport = PaneLayoutSize(width: 375, height: 375)
  static let topBarHeight = Double(DesignTokens.Layout.topBarHeight)
  static let workspaceTabHeight = Double(DesignTokens.Layout.workspaceTabHeight)
  static let topBarControlHeight = Double(DesignTokens.Layout.topBarControlHeight)
  static let workspaceTabMaximumWidth = Double(DesignTokens.Layout.workspaceTabMaximumWidth)
  static let workspaceTabFace = CGFloat(DesignTokens.Layout.workspaceTabFace)
  static let workspaceOverflowButtonWidth = Double(DesignTokens.Layout.workspaceOverflowButtonWidth)
  static let workspaceOverflowPopoverWidth = Double(
    DesignTokens.Layout.workspaceOverflowPopoverWidth)
  static let workspaceOverflowPopoverMaximumHeight = Double(
    DesignTokens.Layout.workspaceOverflowPopoverMaximumHeight)
  static let workspaceTabFadeWidth = TopBarLayoutMetrics.stripFadeWidth
  static let railWidth = Double(DesignTokens.Layout.railWidth)
  static let railButtonSize = Double(DesignTokens.Layout.railButtonSize)

  /// Pane cards fill their footprints; their shadows share the gap (`PaneLayoutSpacing`).
  static let paneHalo = PaneLayoutSpacing.paneHalo
  static let workspaceTabShadowClearance = TopBarLayoutMetrics.tabShadowReach
  static let workspaceTabViewportHeight =
    workspaceTabHeight + 2 * workspaceTabShadowClearance

  static let surfaceFloors = PaneLayoutFloorFormula.surfaceFloors(fonts: fontMetrics)
  static let footprintFloors = PaneLayoutFloorFormula.footprintFloors(
    fonts: fontMetrics, halo: paneHalo)
  static let newPaneSurfaceFloor = PaneLayoutFloorFormula.newPaneChooserSurfaceFloor(
    fonts: fontMetrics)
  static let newPaneFootprintFloor = PaneLayoutFloorFormula.footprint(
    newPaneSurfaceFloor, halo: paneHalo)
  static let sizing = PaneLayoutSizingPolicy(
    floors: footprintFloors,
    gaps: PaneLayoutSpacing.gaps,
    compactFloors: PaneLayoutFloorFormula.compactFootprintFloors(fonts: fontMetrics, halo: paneHalo)
  )
  /// The floors `PaneLayoutFit` lays the stored tree out with in this viewport, so divider
  /// gestures clamp against the floors on screen.
  static func fittedSizing(
    _ tree: PaneLayoutTree, viewport: CGSize, projectPanel: EditorProjectPanelPreference
  ) -> PaneLayoutSizingPolicy {
    let size = PaneLayoutSize(width: viewport.width, height: viewport.height)
    let fit = try? PaneLayoutFit.layout(
      tree: tree, viewport: size, sizing: sizing, projectPanel: projectPanel)
    return fit?.sizing ?? sizing
  }
  static func editorShowsProjectPanel(cardWidth: CGFloat) -> Bool {
    PaneLayoutFloorFormula.editorShowsProjectPanel(
      surfaceWidth: Double(cardWidth), fonts: fontMetrics)
  }
  static let chromePolicy = WritingChromePolicy()
  /// How a writing pane lays out its page in a pane of `size`; nil when the pane is too small.
  static func writingPlan(
    kind: PaneLayoutKind, size: CGSize, font: PaneLayoutFontMetric, fullWidth: Bool = false,
    reviewVisible: Bool = false
  ) -> WritingLayoutPlan? {
    let policy = WritingLayoutPolicy(floors: surfaceFloors, gaps: sizing.gaps)
    return try? policy.layout(
      WritingLayoutRequest(
        kind: kind, viewport: PaneLayoutSize(width: size.width, height: size.height),
        font: font, fullWidth: fullWidth, reviewVisible: reviewVisible))
  }
  static func sizing(newPanePlaceholderId: String) -> PaneLayoutSizingPolicy {
    sizing.overridingFloor(forPaneId: newPanePlaceholderId, with: newPaneFootprintFloor)
  }
  /// The room a new terminal will be drawn in, on a stage of `viewport`.
  static func newTerminalRoom(
    viewport: CGSize, projectPanel: EditorProjectPanelPreference, terminalsOnly: Bool = false
  ) -> NewTerminalRoom {
    NewTerminalRoom(
      stage: PaneLayoutSize(width: viewport.width, height: viewport.height), sizing: sizing,
      halo: paneHalo, cell: MacTerminalFont.cell(), scrollerWidth: MacTerminal.scrollerWidth,
      projectPanel: projectPanel, terminalsOnly: terminalsOnly)
  }
  static let window = PaneLayoutWindowPolicy(
    minimumExercisedViewport: minimumExercisedViewport,
    largestPaneFootprintWidth: sizing.foldedFloors.values.map(\.width).max() ?? 0,
    smallestPaneFootprintHeight: sizing.foldedFloors.values.map(\.height).min() ?? 0,
    standardHorizontalInset: PaneLayoutSpacing.outerMargin,
    topInset: Double(MacTheme.Space.x8), topBarHeight: topBarHeight,
    paneVerticalInset: PaneLayoutSpacing.outerMargin, railWidth: railWidth,
    railMinimumHeight: AppRailScrollMetrics.minimumHeight(
      ringCount: UsageProvider.allCases.count),
    topBarMinimumWidth: ceil(
      topBar.minimumBarWidth(leadingSpace: Double(DesignTokens.Layout.topBarLeadingInset))))

  /// What the top bar gives up, and in what order, in a narrow window (`TopBarLayoutPolicy`).
  static let topBar = TopBarLayoutPolicy(
    metrics: .designed(
      titleDigitWidth: textWidth(
        "0", named: MacTheme.chromeFamily, size: MacTheme.TypeScale.caption),
      badgeDigitWidth: textWidth(
        "0", named: MacTheme.chromeFamily, size: MacTheme.TypeScale.micro)))

  /// The width of `text` in the bold face of `name`, a little wider than the semibold the top bar
  /// draws in, so a part is never given less than it needs.
  static func textWidth(_ text: String, named name: String, size: CGFloat) -> Double {
    let face = NSFontManager.shared.convert(
      font(named: name, size: size), toHaveTrait: .boldFontMask)
    return ceil(Double((text as NSString).size(withAttributes: [.font: face]).width))
  }

  /// The smallest window the chrome fits: the open rail beside the widest folded pane, and the
  /// top bar whole over the shortest one. `minimumExercisedViewport` is the floor report's own.
  static let minimumWindow = PaneLayoutSize(
    width: max(minimumExercisedViewport.width, ceil(window.minimumWindowWidth)),
    height: max(minimumExercisedViewport.height, ceil(window.minimumWindowHeight)))

  static let paneHeader = PaneHeaderLayoutPolicy(
    metrics: PaneHeaderLayoutMetrics(
      horizontalPadding: 2 * Double(MacTheme.Space.x12),
      spacing: Double(MacTheme.Space.x7),
      stateDotWidth: PaneLayoutContentMetrics.genericPaneHeaderStateDotWidth,
      readableTitleWidth: ceil(
        PaneLayoutContentMetrics.genericPaneHeaderReadableTitleCharacters
          * metric(
            font(named: PaneInteriorFont.uiFamily, size: MacTheme.TypeScale.body), character: "0"
          ).characterWidth),
      summaryWidth: ceil(
        PaneLayoutContentMetrics.genericPaneHeaderTickerMinimumWidth
          + Double(AgentTickerMetrics.trailingPadding + PaneInteriorMetrics.tightSpacing)
          + PaneLayoutContentMetrics.genericPaneHeaderElapsedCharacters
          * metric(
            font(named: MacTheme.monoFamily, size: MacTheme.TypeScale.small), character: "0"
          ).characterWidth),
      statusWidth: statusWordWidth,
      actionWidth: PaneLayoutContentMetrics.genericPaneHeaderActionWidth,
      modeWidth: PaneLayoutContentMetrics.genericPaneHeaderModeChipWidth,
      optionalSummaryWidth: ceil(
        PaneLayoutContentMetrics.genericPaneHeaderFolderCharacters
          * metric(
            font(named: MacTheme.monoFamily, size: MacTheme.TypeScale.small), character: "0"
          ).characterWidth)))

  /// The widest status word at the weight the header draws it in (the bold face, which is a
  /// little wider than the semibold one), so the word never needs truncating.
  private static var statusWordWidth: Double {
    let face = NSFontManager.shared.convert(
      font(named: PaneInteriorFont.uiFamily, size: MacTheme.TypeScale.small),
      toHaveTrait: .boldFontMask)
    let word = AgentPaneStatusPresentation.longestTitle as NSString
    return ceil(Double(word.size(withAttributes: [.font: face]).width))
  }

  static func paneHeaderAvailableWidth(cardWidth: CGFloat) -> Double {
    max(
      0,
      Double(cardWidth) - 2 * PaneLayoutContentMetrics.paneCardInset
        - paneHeader.metrics.horizontalPadding)
  }

  /// Whether an editor whose text area (beside its project panel) is `textAreaWidth` wide has the
  /// room for the Markdown preview next to its lines.
  static func editorShowsPreview(textAreaWidth: CGFloat) -> Bool {
    PaneLayoutFloorFormula.editorShowsPreview(
      textAreaWidth: Double(textAreaWidth), fonts: fontMetrics)
  }

  private static let fontMetrics = PaneLayoutFontMetrics(
    terminal: MacTerminalFont.cell(),
    editor: metric(
      font(named: MacTheme.monoFamily, size: PaneLayoutContentMetrics.editorFontPointSize),
      character: "0"),
    chrome: metric(
      font(named: MacTheme.chromeFamily, size: MacTheme.TypeScale.control), character: "0"),
    agent: metric(
      font(named: PaneInteriorFont.uiFamily, size: PaneInteriorMetrics.bodyPointSize),
      character: "0"),
    prose: proseMetric(for: .reading_serif),
    screenplay: screenplayMetric)

  static let screenplayMetric = metric(
    font(named: MacTheme.screenplayFamily, size: PaneLayoutContentMetrics.screenplayFontPointSize),
    character: "0")

  static func proseMetric(for font: WritingFont) -> PaneLayoutFontMetric {
    let measured = metric(
      MacTheme.proseNSFont(font, PaneLayoutContentMetrics.textFontPointSize),
      character: "0")
    return PaneLayoutFontMetric(
      characterWidth: measured.characterWidth,
      lineHeight: PaneLayoutContentMetrics.textLineHeight,
      pointSize: PaneLayoutContentMetrics.textFontPointSize)
  }

  private static func font(named name: String, size: CGFloat) -> NSFont {
    guard let font = NSFont(name: name, size: size) else {
      assertionFailure("Missing bundled pane-layout font: \(name)")
      return NSFont.systemFont(ofSize: size)
    }
    return font
  }

  private static func metric(_ font: NSFont, character: String) -> PaneLayoutFontMetric {
    let coreTextFont = font as CTFont
    let characterWidth = (character as NSString).size(withAttributes: [.font: font]).width
    let lineHeight = ceil(
      CTFontGetAscent(coreTextFont) + CTFontGetDescent(coreTextFont)
        + CTFontGetLeading(coreTextFont))
    return PaneLayoutFontMetric(
      characterWidth: Double(characterWidth), lineHeight: Double(lineHeight),
      pointSize: Double(font.pointSize))
  }
}
