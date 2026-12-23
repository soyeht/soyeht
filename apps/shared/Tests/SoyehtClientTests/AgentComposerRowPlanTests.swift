#if os(macOS)
  import AppKit
  import SwiftUI
  import Testing

  @testable import SoyehtClient

  /// The harness chip and three selectors as wide as a Mac pane draws them.
  private let chips = AgentComposerChipWidths(
    harness: 100, model: 120, effort: 60, permission: 110)

  private func plan(_ width: Double) -> AgentComposerRowPlan {
    .plan(rowWidth: width, chips: chips, hasContext: true)
  }

  private func shown(
    percentage: Bool = false, context: Bool = true, dictation: Bool = true,
    overflow: [AgentComposerSelector] = [], model: Double? = nil, harness: Double? = nil
  ) -> AgentComposerRowPlan {
    AgentComposerRowPlan(
      showsContext: context, showsContextPercentage: percentage, showsDictation: dictation,
      overflow: overflow, modelWidth: model, harnessWidth: harness)
  }

  /// The order in which the control row gives way as it narrows, at the width where each step
  /// begins: the percentage, the model chip's name, permission, effort and model into "more",
  /// the harness chip's name, then the gauge and the mic. A step that frees room gives a chip
  /// cut before it its whole name back.
  @Test func theControlRowGivesWayInTheStatedOrder() {
    let all: [AgentComposerSelector] = [.model, .effort, .permission]
    #expect(plan(574) == shown(percentage: true))
    #expect(plan(573) == shown())
    #expect(plan(538) == shown())
    #expect(plan(537) == shown(model: 119))
    #expect(plan(490) == shown(model: 72))
    #expect(plan(489) == shown(overflow: [.permission]))
    #expect(plan(455) == shown(overflow: [.permission], model: 119))
    #expect(plan(408) == shown(overflow: [.permission], model: 72))
    #expect(plan(407) == shown(overflow: [.effort, .permission]))
    #expect(plan(344) == shown(overflow: [.effort, .permission], model: 72))
    #expect(plan(343) == shown(overflow: all))
    #expect(plan(268) == shown(overflow: all))
    #expect(plan(267) == shown(overflow: all, harness: 99))
    #expect(plan(240) == shown(overflow: all, harness: 72))
    #expect(plan(239) == shown(context: false, overflow: all, harness: 99))
    #expect(plan(212) == shown(context: false, overflow: all, harness: 72))
    #expect(plan(211) == shown(context: false, dictation: false, overflow: all))
    #expect(plan(0) == shown(context: false, dictation: false, overflow: all))
  }

  /// At every width a pane has, what the plan draws fits in the row, the ring is whole and every
  /// selector is in the row or behind "more"; widening the row never takes anything away.
  @Test(arguments: [
    AgentComposerChipWidths(harness: 100, model: 120, effort: 60, permission: 110),
    AgentComposerChipWidths(harness: 130, model: 210, permission: 150),
    AgentComposerChipWidths(harness: 90, effort: 70),
    AgentComposerChipWidths(harness: 112),
  ])
  func noControlIsEverDrawnOverAnother(chips: AgentComposerChipWidths) {
    var narrower: AgentComposerRowPlan?
    // The narrowest agent pane leaves the row about 265 points.
    for width in stride(from: 250.0, through: 900, by: 1) {
      let plan = AgentComposerRowPlan.plan(rowWidth: width, chips: chips, hasContext: true)
      #expect(plan.width(chips) <= width, "\(width): \(plan)")
      #expect(plan.showsContext && plan.showsDictation, "\(width)")
      #expect(plan.overflow.allSatisfy { chips.width(of: $0) != nil }, "\(width)")
      if let narrower {
        #expect(plan.overflow.count <= narrower.overflow.count, "\(width)")
        #expect(
          !narrower.showsContextPercentage || plan.showsContextPercentage, "\(width)")
      }
      narrower = plan
    }
  }

  @Test func aRowWithoutContextNeverShowsTheGauge() {
    let plan = AgentComposerRowPlan.plan(rowWidth: 1000, chips: chips, hasContext: false)
    #expect(!plan.showsContext && !plan.showsContextPercentage && plan.showsDictation)
    #expect(plan.overflow.isEmpty && plan.modelWidth == nil && plan.harnessWidth == nil)
  }

  /// The composer of a narrow pane: the control row keeps its controls apart and the placeholder
  /// stays on one line. With `SOYEHT_DESIGN_SHOTS_DIR` set, each render is written there.
  @MainActor @Test(arguments: [300.0, 340.0, 480.0])
  func theComposerFitsANarrowPane(paneWidth: Double) throws {
    PaneInteriorRendering.registerFonts()
    let colors = SoyehtThemeColorSet(palette: TerminalColorTheme.neoMilk.palette)
    let client = PaneInteriorFixture.client()
    let view = AgentConversationView(
      client: client, paneId: PaneInteriorFixture.paneId, showsConfiguration: false,
      style: .pane(colors)
    ) { Text("Codex") }
    .padding(PaneLayoutContentMetrics.paneCardInset).paneShell(colors)
    .padding(PaneLayoutSpacing.outerMargin).background(colors.canvas)
    let size = CGSize(
      width: paneWidth + 2 * PaneLayoutSpacing.outerMargin,
      height: 560)
    let bitmap = try #require(PaneInteriorRendering.bitmap(view, size: size))
    if let directory = ProcessInfo.processInfo.environment["SOYEHT_DESIGN_SHOTS_DIR"] {
      let url = URL(fileURLWithPath: directory)
        .appendingPathComponent("composer-\(Int(paneWidth)).png")
      try bitmap.representation(using: .png, properties: [:])?.write(to: url)
    }
  }
#endif
