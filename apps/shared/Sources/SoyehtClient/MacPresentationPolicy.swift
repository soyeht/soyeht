import SoyehtTheme

public enum MacSheetKind: String, CaseIterable, Equatable, Sendable {
  case pairing
  case pairRequest
  case writingCreate
  case ideaEditor
  case editorHistory
  case editorConflict
  case editorReferences
  case editorDiff
  case editorPalette
  case reviewComment
  case editorDiscard
  case question
  case projectTrust
  case uninstall
  case moveSession
  case needsYou
  case newTask
  case taskDetail
  case crashNotice
  case addMachine
  case harnessEditor
  case skillDraft
  case avatarSettings
  case preferences
}

public enum MacSheetNavigation: Equatable, Sendable {
  case sidebar
  case stack
}

public struct MacSheetLayoutPlan: Equatable, Sendable {
  public var width: Double
  public var height: Double?
  public var navigation: MacSheetNavigation
  /// What the window offers a sheet that is as tall as its content (`ScrollingSheet`); none when the
  /// sheet has a height, or no window was measured.
  public var heightLimit: Double?

  public init(
    width: Double, height: Double?, navigation: MacSheetNavigation, heightLimit: Double? = nil
  ) {
    self.width = width
    self.height = height
    self.navigation = navigation
    self.heightLimit = heightLimit
  }
}

public struct MacSheetLayoutMetrics: Equatable, Sendable {
  public var windowInset: Double
  public var compactPreferencesWidth: Double
  public var compactNavigationRowHeight: Double
  public var compactNavigationIconWidth: Double

  public init(
    windowInset: Double, compactPreferencesWidth: Double,
    compactNavigationRowHeight: Double, compactNavigationIconWidth: Double
  ) {
    self.windowInset = windowInset
    self.compactPreferencesWidth = compactPreferencesWidth
    self.compactNavigationRowHeight = compactNavigationRowHeight
    self.compactNavigationIconWidth = compactNavigationIconWidth
  }

  public static let standard = MacSheetLayoutMetrics(
    windowInset: Double(DesignTokens.Layout.coverWindowInset),
    compactPreferencesWidth: 700,
    compactNavigationRowHeight: 40,
    compactNavigationIconWidth: 18)
}

/// One inventory and one fit rule for every fixed-size Mac sheet and cover of the window.
public struct MacSheetLayoutPolicy: Equatable, Sendable {
  public var metrics: MacSheetLayoutMetrics

  public init(metrics: MacSheetLayoutMetrics = .standard) {
    self.metrics = metrics
  }

  public func plan(
    for kind: MacSheetKind, available: PaneLayoutSize?
  ) -> MacSheetLayoutPlan {
    let preferred = preferredSize(for: kind)
    guard let available else {
      return MacSheetLayoutPlan(
        width: preferred.width, height: preferred.height, navigation: .sidebar)
    }
    let widthLimit = usable(available.width, fallback: preferred.width)
    let heightLimit = usable(available.height, fallback: preferred.height ?? 0)
    let width = min(preferred.width, widthLimit)
    let height = preferred.height.map { min($0, heightLimit) }
    let navigation: MacSheetNavigation =
      kind == .preferences && width < metrics.compactPreferencesWidth ? .stack : .sidebar
    return MacSheetLayoutPlan(
      width: width, height: height, navigation: navigation,
      heightLimit: height == nil && heightLimit > 0 ? heightLimit : nil)
  }

  public func preferredSize(for kind: MacSheetKind) -> (width: Double, height: Double?) {
    switch kind {
    case .pairing: (520, 720)
    case .pairRequest: (Double(DesignTokens.Layout.pairRequestWidth), nil)
    case .writingCreate: (430, nil)
    case .ideaEditor: (520, nil)
    case .editorHistory: (820, 560)
    case .editorConflict: (920, 580)
    case .editorReferences: (560, 420)
    case .editorDiff: (980, 620)
    case .editorPalette: (Double(DesignTokens.Layout.editorPaletteWidth), nil)
    case .reviewComment: (480, nil)
    case .editorDiscard, .projectTrust, .question: (420, nil)
    case .uninstall: (Double(DesignTokens.Sheet.width), nil)
    case .moveSession: (DesignTokens.Layout.taskSheetWidth, nil)
    case .needsYou: (Double(DesignTokens.Layout.needsYouPickerWidth), nil)
    case .newTask: (Double(DesignTokens.Layout.newTaskSheetWidth), nil)
    case .taskDetail:
      (Double(DesignTokens.Layout.taskSheetWidth), Double(DesignTokens.Layout.taskSheetHeight))
    case .crashNotice: (Double(DesignTokens.Layout.crashNoticeWidth), nil)
    case .addMachine: (460, nil)
    case .harnessEditor: (560, nil)
    case .avatarSettings, .skillDraft: (560, 720)
    case .preferences:
      (Double(DesignTokens.Preferences.width), Double(DesignTokens.Preferences.height))
    }
  }

  private func usable(_ available: Double, fallback: Double) -> Double {
    guard available.isFinite, available > 0 else { return fallback }
    return max(0, available - 2 * metrics.windowInset)
  }
}

public struct WritingBeatBoardHeaderPlan: Equatable, Sendable {
  public var showsActionTitles: Bool

  public init(showsActionTitles: Bool) {
    self.showsActionTitles = showsActionTitles
  }
}

public struct WritingBeatBoardHeaderPolicy: Equatable, Sendable {
  public var titledActionsMinimumWidth: Double

  public init(titledActionsMinimumWidth: Double = 520) {
    self.titledActionsMinimumWidth = titledActionsMinimumWidth
  }

  public func plan(viewportWidth: Double) -> WritingBeatBoardHeaderPlan {
    WritingBeatBoardHeaderPlan(
      showsActionTitles: viewportWidth.isFinite && viewportWidth >= titledActionsMinimumWidth)
  }
}
