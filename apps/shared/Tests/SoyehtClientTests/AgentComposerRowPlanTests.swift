#if os(macOS)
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

  /// A mode that approves everything behind "more" adds its shield to the control, and the steps
  /// after it begin that much earlier; a host with no harness chip leaves its room to the rest.
  @Test func theShieldAndAHostWithoutAHarnessChipMoveTheSteps() {
    var warning = chips
    warning.permissionWarns = true
    let at = { (width: Double) in
      AgentComposerRowPlan.plan(rowWidth: width, chips: warning, hasContext: true)
    }
    #expect(at(489) == shown(overflow: [.permission]))
    #expect(at(468) == shown(overflow: [.permission], model: 119))
    #expect(at(343) == shown(overflow: [.model, .effort, .permission]))
    #expect(at(281) == shown(overflow: [.model, .effort, .permission]))
    #expect(at(280) == shown(overflow: [.model, .effort, .permission], harness: 99))
    var bare = chips
    bare.harness = 0
    let phone = { (width: Double) in
      AgentComposerRowPlan.plan(rowWidth: width, chips: bare, hasContext: true)
    }
    #expect(phone(390) == shown(model: 76))
    #expect(phone(343) == shown(overflow: [.permission], model: 111))
  }

  /// The row is never wider than the host's from 193 points up: "+", the harness chip cut to its
  /// minimum, "more" with the shield and send, when the gauge and the mic have given way. They
  /// stay from 253 points, and the narrowest pane and phone leave the row about 258 or more.
  /// Widening the row never takes anything away.
  @Test(arguments: [
    AgentComposerChipWidths(harness: 100, model: 120, effort: 60, permission: 110),
    AgentComposerChipWidths(
      harness: 190, model: 210, effort: 80, permission: 150, permissionWarns: true),
    AgentComposerChipWidths(harness: 130, model: 210, permission: 150, permissionWarns: true),
    AgentComposerChipWidths(model: 120, effort: 60, permission: 110, permissionWarns: true),
    AgentComposerChipWidths(harness: 90, effort: 70),
    AgentComposerChipWidths(harness: 112),
  ])
  func noControlIsEverDrawnOverAnother(chips: AgentComposerChipWidths) {
    var narrower: AgentComposerRowPlan?
    for width in stride(from: 193.0, through: 900, by: 1) {
      let plan = AgentComposerRowPlan.plan(rowWidth: width, chips: chips, hasContext: true)
      #expect(plan.width(chips) <= width, "\(width): \(plan)")
      #expect(width < 253 || plan.showsContext && plan.showsDictation, "\(width)")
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
#endif
