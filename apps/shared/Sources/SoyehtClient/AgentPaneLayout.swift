import SwiftUI

/// The rows of an agent pane's column, which the layout tells apart by their slot. The stage and
/// its controls are the avatar's: `AgentPaneLayout` places them by where the pane puts the avatar.
enum AgentPaneSlot: Hashable {
  case task, banner, stage, controls, conversation
}

struct AgentPaneSlotKey: LayoutValueKey {
  static let defaultValue = AgentPaneSlot.conversation
}

/// One row as the layout measures it: the height it likes, and the least it can be given.
struct AgentPaneRow: Equatable {
  let slot: AgentPaneSlot
  let ideal: CGFloat
  let minimum: CGFloat
}

/// Which rows of an agent pane's column are shown, and how tall, in a body of a given height. It
/// is a plain function of the heights, so the rule that says what gives way is tested without a
/// view, and the view that uses it is tested against the floor (`PaneContentFloorTests`).
enum AgentPaneFit {
  /// The rows a short pane gives up, first first. The avatar is the picture; the task row and
  /// the banner come next. The conversation is not on the list: its minimum is the composer, the
  /// rows under it and the room for the buttons of a request that waits.
  static let giveUpOrder: [AgentPaneSlot] = [.stage, .task, .banner]

  /// What the rows need at their minimum, with the gaps between them.
  private static func needed(_ rows: [AgentPaneRow], spacing: CGFloat) -> CGFloat {
    let shown = rows.filter { $0.slot == .conversation || $0.ideal > 0 }
    return shown.reduce(0) { $0 + $1.minimum } + spacing * CGFloat(max(0, shown.count - 1))
  }

  /// Whether every row fits at its minimum: none is given up.
  static func fits(rows: [AgentPaneRow], available: CGFloat, spacing: CGFloat) -> Bool {
    needed(rows, spacing: spacing) <= available
  }

  /// The height of each row that is shown. A row that is given up is not in the result.
  ///
  /// `available` is the body's height and `spacing` the gap between shown rows. The conversation
  /// takes what the other rows leave. In the record of a session that moved away (`isRecord`) the
  /// banner is never given up: it is the way to bring the session back, and the conversation, which
  /// has no composer there, gives up its height instead.
  static func heights(
    rows: [AgentPaneRow], available: CGFloat, spacing: CGFloat, isRecord: Bool = false
  ) -> [AgentPaneSlot: CGFloat] {
    var kept = rows.filter { $0.slot == .conversation || $0.ideal > 0 }
    let order = isRecord ? giveUpOrder.filter { $0 != .banner } : giveUpOrder
    for slot in order where needed(kept, spacing: spacing) > available {
      kept.removeAll { $0.slot == slot }
    }
    var heights: [AgentPaneSlot: CGFloat] = [:]
    for row in kept where row.slot != .conversation { heights[row.slot] = row.ideal }
    let others = heights.values.reduce(0, +) + spacing * CGFloat(max(0, kept.count - 1))
    let conversation = isRecord ? 0 : kept.first { $0.slot == .conversation }?.minimum ?? 0
    heights[.conversation] = max(conversation, available - others)
    return heights
  }
}

/// The layout of `AgentPaneColumn`: its rows top to bottom, with what `AgentPaneFit` decides, and
/// the avatar where `AvatarPlacement` puts it: at the left of the rows when the pane is wide
/// enough for the conversation beside it, above them otherwise. It reports the size it is
/// offered, never more: a column whose rows need more than the pane has gives rows up, it does
/// not grow the pane's card past its slot.
struct AgentPaneLayout: Layout {
  /// Whether the pane has an avatar: its stage and controls are in the slots.
  let hasAvatar: Bool
  /// The width the conversation needs to show its composer: the floor of the agent pane.
  let conversationMinimumWidth: CGFloat
  /// The pane is the record of a session that moved away: its banner stays (`AgentPaneFit`).
  var isRecord = false

  private func view(_ slot: AgentPaneSlot, in subviews: Subviews) -> LayoutSubview? {
    subviews.first { $0[AgentPaneSlotKey.self] == slot }
  }

  /// The task row, the banner and the conversation, measured at `width`.
  private func rows(_ subviews: Subviews, width: CGFloat) -> [AgentPaneRow] {
    subviews.compactMap { view in
      let slot = view[AgentPaneSlotKey.self]
      guard slot == .task || slot == .banner || slot == .conversation else { return nil }
      let ideal = view.sizeThatFits(ProposedViewSize(width: width, height: nil)).height
      let shortest = view.sizeThatFits(ProposedViewSize(width: width, height: 0)).height
      return AgentPaneRow(
        slot: slot, ideal: ideal, minimum: slot == .conversation ? min(ideal, shortest) : ideal)
    }
  }

  /// The height of the avatar's line and buttons where they have `width`: a notice wraps.
  private func controlsHeight(_ subviews: Subviews, width: CGFloat) -> CGFloat {
    view(.controls, in: subviews)?
      .sizeThatFits(ProposedViewSize(width: width, height: nil)).height ?? 0
  }

  /// Where the pane puts the avatar, and what it was measured with. A narrower avatar has a taller
  /// notice under it, which can make the avatar smaller still: the height under the square is
  /// the one at the square's own width, and it only grows, so this ends.
  private func place(_ subviews: Subviews, in size: CGSize) -> (AvatarPlaceNeeds, AvatarPlace) {
    var needs = self.needs(subviews)
    while true {
      let place = AvatarPlacement.place(width: size.width, height: size.height, needs: needs)
      let under =
        controlsHeight(subviews, width: place.side) + PaneInteriorMetrics.compactSpacing
      guard !place.compact, under > needs.under else { return (needs, place) }
      needs.under = under
    }
  }

  /// What the pane keeps for the conversation and what the avatar takes, for the rule that places
  /// the avatar. The height under the square is the controls' line and buttons.
  private func needs(_ subviews: Subviews) -> AvatarPlaceNeeds {
    let largest = DesignTokens.Layout.avatarDockSide
    let controls = controlsHeight(subviews, width: largest)
    return AvatarPlaceNeeds(
      conversationWidth: conversationMinimumWidth + PaneLayoutContentMetrics.agentBodySpacing,
      conversationHeight: PaneLayoutContentMetrics.agentTranscriptFixtureHeight
        + PaneLayoutContentMetrics.agentComposerFixtureHeight,
      under: controls + PaneInteriorMetrics.compactSpacing,
      underWidth: AvatarPlacement.voiceButtonsWidth,
      insetX: PaneInteriorMetrics.cardPadding, insetY: PaneInteriorMetrics.cardVerticalPadding,
      largest: largest, smallest: DesignTokens.Layout.avatarStageCollapsedHeight)
  }

  func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
    let width = proposal.width ?? subviews.map { $0.sizeThatFits(.unspecified).width }.max() ?? 0
    if let height = proposal.height { return CGSize(width: width, height: height) }
    let shown = rows(subviews, width: width).filter { $0.ideal > 0 }
    let avatar = hasAvatar ? needs(subviews) : nil
    let band = avatar.map { $0.insetY + $0.largest + $0.under } ?? 0
    return CGSize(
      width: width,
      height: shown.reduce(band) { $0 + $1.ideal }
        + PaneLayoutContentMetrics.agentBodySpacing
        * CGFloat(max(0, shown.count - 1 + (avatar == nil ? 0 : 1))))
  }

  func placeSubviews(
    in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
  ) {
    let placer = Placer(subviews, isRecord: isRecord)
    defer { placer.giveUpTheRest() }
    guard hasAvatar else {
      placer.column(rows(subviews, width: bounds.width), in: bounds)
      return
    }
    let (avatar, place) = self.place(subviews, in: bounds.size)
    let gap = PaneInteriorMetrics.compactSpacing
    switch place.dock {
    case .left:
      let origin = CGPoint(x: bounds.minX + avatar.insetX, y: bounds.minY + avatar.insetY)
      placer.avatar(
        at: origin, side: place.side,
        controls: CGSize(width: place.side, height: avatar.under - gap))
      // The rows start a row's gap from the square, which the conversation's width counted.
      let leading = avatar.insetX + place.side + PaneLayoutContentMetrics.agentBodySpacing
      let beside = CGRect(
        x: bounds.minX + leading, y: bounds.minY, width: bounds.width - leading,
        height: bounds.height)
      placer.column(rows(subviews, width: beside.width), in: beside)
    case .top:
      // Under its square, the avatar's line and buttons; beside it, when the pane has no room
      // under it.
      let others = rows(subviews, width: bounds.width)
      func band(_ place: AvatarPlace) -> CGFloat {
        guard place.compact else { return avatar.insetY + place.side + avatar.under }
        let beside = bounds.width - 2 * avatar.insetX - place.side - gap
        return avatar.insetY + max(place.side, controlsHeight(subviews, width: beside))
      }
      func stage(_ place: AvatarPlace) -> [AgentPaneRow] {
        others + [AgentPaneRow(slot: .stage, ideal: band(place), minimum: band(place))]
      }
      // With the task row and the banner above it the avatar may not fit at the size the rule
      // gave it: it is the smallest, and given up only when even that does not fit.
      var place = place
      let spacing = PaneLayoutContentMetrics.agentBodySpacing
      if !place.compact,
        !AgentPaneFit.fits(rows: stage(place), available: bounds.height, spacing: spacing)
      {
        place = AvatarPlace(dock: .top, side: avatar.smallest, compact: true)
      }
      let placed = place
      placer.column(stage(placed), in: bounds) { band in
        let origin = CGPoint(
          x: placed.compact ? band.minX + avatar.insetX : band.midX - placed.side / 2,
          y: band.minY + avatar.insetY)
        let beside = origin.x + placed.side + gap
        placer.avatar(
          at: origin, side: placed.side, beside: placed.compact,
          controls: placed.compact
            ? CGSize(width: band.maxX - avatar.insetX - beside, height: band.maxY - origin.y)
            : CGSize(width: placed.side, height: avatar.under - gap))
      }
    }
  }
}

/// Puts the rows of one pass in place, each once: SwiftUI wants every subview placed, and a row
/// that is given up is offered no room at all, so its slot shows nothing.
private final class Placer {
  private let subviews: AgentPaneLayout.Subviews
  private let isRecord: Bool
  private var placed: Set<AgentPaneSlot> = []

  init(_ subviews: AgentPaneLayout.Subviews, isRecord: Bool) {
    self.subviews = subviews
    self.isRecord = isRecord
  }

  func put(_ slot: AgentPaneSlot, at origin: CGPoint, size: CGSize) {
    guard !placed.contains(slot),
      let view = subviews.first(where: { $0[AgentPaneSlotKey.self] == slot })
    else { return }
    placed.insert(slot)
    view.place(at: origin, anchor: .topLeading, proposal: ProposedViewSize(size))
  }

  /// The avatar's square at `origin`, and its controls under it or, when `beside`, to its right.
  func avatar(
    at origin: CGPoint, side: CGFloat, beside: Bool = false, controls: CGSize
  ) {
    let gap = PaneInteriorMetrics.compactSpacing
    put(.stage, at: origin, size: CGSize(width: side, height: side))
    put(
      .controls,
      at: beside
        ? CGPoint(x: origin.x + side + gap, y: origin.y)
        : CGPoint(x: origin.x, y: origin.y + side + gap),
      size: controls)
  }

  func giveUpTheRest() {
    for view in subviews where !placed.contains(view[AgentPaneSlotKey.self]) {
      placed.insert(view[AgentPaneSlotKey.self])
      view.place(at: .zero, anchor: .topLeading, proposal: .zero)
    }
  }

  /// The rows one under the other in `bounds`, as `AgentPaneFit` sizes them. The avatar's band,
  /// when the pane has one in its rows, is placed by `band`.
  func column(_ rows: [AgentPaneRow], in bounds: CGRect, band: ((CGRect) -> Void)? = nil) {
    let spacing = PaneLayoutContentMetrics.agentBodySpacing
    let heights = AgentPaneFit.heights(
      rows: rows, available: bounds.height, spacing: spacing, isRecord: isRecord)
    var y = bounds.minY
    for slot in [AgentPaneSlot.task, .banner, .stage, .conversation] {
      guard let height = heights[slot] else { continue }
      let row = CGRect(x: bounds.minX, y: y, width: bounds.width, height: height)
      if slot == .stage {
        band?(row)
      } else {
        put(slot, at: row.origin, size: row.size)
      }
      if height > 0 { y += height + spacing }
    }
  }
}

/// The slot of one row: the row's view, drawn at the size the column's layout asks for. A row the
/// column gives up is offered no width and no height, and the slot then has no size and clips what
/// it holds, so a view with a height of its own (a fixed frame) is not drawn past it.
struct AgentPaneSlotLayout: Layout {
  func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
    guard let view = subviews.first, proposal != .zero else { return .zero }
    return view.sizeThatFits(proposal)
  }

  func placeSubviews(
    in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
  ) {
    subviews.first?.place(at: bounds.origin, anchor: .topLeading, proposal: proposal)
  }
}
