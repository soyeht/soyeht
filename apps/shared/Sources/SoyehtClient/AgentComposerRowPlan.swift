/// A selector chip of the composer's control row after the harness's, in the row's order.
public enum AgentComposerSelector: CaseIterable, Sendable {
  case model, effort, permission

  /// The name it is read as, and listed under in "more".
  var title: String {
    switch self {
    case .model: "Model"
    case .effort: "Reasoning effort"
    case .permission: "Permission mode"
    }
  }
}

/// The natural widths of the control row's chips: 0 for the harness chip of a host that draws
/// none, nil for a selector the harness does not have.
public struct AgentComposerChipWidths: Equatable, Sendable {
  public var harness: Double
  public var model: Double?
  public var effort: Double?
  public var permission: Double?
  /// The current mode approves everything, so "more" shows its shield when it holds the mode.
  public var permissionWarns: Bool

  public init(
    harness: Double = 0, model: Double? = nil, effort: Double? = nil, permission: Double? = nil,
    permissionWarns: Bool = false
  ) {
    self.permissionWarns = permissionWarns
    self.harness = harness
    self.model = model
    self.effort = effort
    self.permission = permission
  }

  func width(of selector: AgentComposerSelector) -> Double? {
    switch selector {
    case .model: model
    case .effort: effort
    case .permission: permission
    }
  }
}

/// What the composer's control row shows at its width, so that no control is ever drawn over
/// another. "+", the harness chip and send always stay. The rest gives way in this order: the
/// context gauge's percentage; the model chip shortens; the permission, effort and model
/// selectors move into "more", one after another; the harness chip shortens; then, at widths no
/// pane has, the gauge and the mic. A chip shortens down to `chipMinimumWidth`.
public struct AgentComposerRowPlan: Equatable, Sendable {
  public var showsContext: Bool
  public var showsContextPercentage: Bool
  public var showsDictation: Bool
  /// The selectors behind "more", in the row's order.
  public var overflow: [AgentComposerSelector] = []
  /// The width the model chip is cut to; nil draws it whole.
  public var modelWidth: Double?
  /// The width the harness chip is cut to; nil draws it whole.
  public var harnessWidth: Double?

  public static func plan(
    rowWidth: Double, chips: AgentComposerChipWidths, hasContext: Bool
  ) -> AgentComposerRowPlan {
    var step = AgentComposerRowPlan(
      showsContext: hasContext, showsContextPercentage: hasContext, showsDictation: true)
    if step.width(chips) <= rowWidth { return step }
    step.showsContextPercentage = false
    if let fitted = step.fitted(chips, in: rowWidth) { return fitted }
    let present = AgentComposerSelector.allCases.filter { chips.width(of: $0) != nil }
    for selector in [AgentComposerSelector.permission, .effort, .model]
    where present.contains(selector) {
      step.overflow = present.filter { step.overflow.contains($0) || $0 == selector }
      if let fitted = step.fitted(chips, in: rowWidth) { return fitted }
    }
    step.showsContext = false
    if let fitted = step.fitted(chips, in: rowWidth) { return fitted }
    step.showsDictation = false
    return step.fitted(chips, in: rowWidth) ?? step
  }

  /// The width of the row drawn as this plan says.
  func width(_ chips: AgentComposerChipWidths) -> Double {
    let button = Double(AgentComposerMetrics.controlHeight)
    var items = [button]
    let harness = harnessWidth ?? chips.harness
    if harness > 0 { items.append(harness) }
    for selector in AgentComposerSelector.allCases where !overflow.contains(selector) {
      guard let natural = chips.width(of: selector) else { continue }
      items.append(selector == .model ? modelWidth ?? natural : natural)
    }
    if !overflow.isEmpty {
      let warns = chips.permissionWarns && overflow.contains(.permission)
      items.append(warns ? button + Double(AgentComposerMetrics.shieldSize) : button)
    }
    if showsContext {
      var gauge = Double(
        AgentComposerMetrics.ringDiameter + 2 * AgentComposerMetrics.contextHorizontalPadding)
      if showsContextPercentage {
        gauge +=
          Double(AgentComposerMetrics.contextSpacing) + AgentComposerMetrics.contextPercentageWidth
      }
      items.append(gauge)
    }
    if showsDictation { items.append(button) }
    items.append(Double(AgentComposerMetrics.sendWidth))
    return items.reduce(0, +)
      + Double(items.count - 1) * Double(AgentComposerMetrics.controlSpacing)
  }

  /// This plan, with one chip cut as far as it must be to fit; nil when that is not enough. The
  /// model chip is cut while it is in the row, and the harness chip once no selector is.
  private func fitted(
    _ chips: AgentComposerChipWidths, in rowWidth: Double
  ) -> AgentComposerRowPlan? {
    let excess = width(chips) - rowWidth
    if excess <= 0 { return self }
    let inRow = AgentComposerSelector.allCases.filter {
      chips.width(of: $0) != nil && !overflow.contains($0)
    }
    if inRow.contains(.model), let natural = chips.model {
      return cut(natural, by: excess).map { width in
        var plan = self
        plan.modelWidth = width
        return plan
      }
    }
    guard inRow.isEmpty else { return nil }
    return cut(chips.harness, by: excess).map { width in
      var plan = self
      plan.harnessWidth = width
      return plan
    }
  }

  private func cut(_ natural: Double, by excess: Double) -> Double? {
    let width = natural - excess
    return width >= AgentComposerMetrics.chipMinimumWidth ? width : nil
  }
}
