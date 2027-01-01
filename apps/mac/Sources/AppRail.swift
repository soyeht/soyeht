import SoyehtClient
import SoyehtProtocol
import SwiftUI

struct AppRail: View {
  @Bindable var client: EngineClient
  @Environment(UpdateChecker.self) private var updates
  let destination: WorkspaceDestination
  let onSelect: (WorkspaceDestination) -> Void
  let onSettings: () -> Void
  let onUsageDetails: (UsageProvider) -> Void
  /// How tall the items' content is when nothing is scrolled: it decides whether the list fits.
  @State private var contentHeight: CGFloat = 0
  /// How far the list is scrolled: an item that scrolled out of it draws no raised surface.
  @State private var scrollOffset: CGFloat = 0
  @State private var position = ScrollPosition()
  /// The one place that knows which usage ring's details are open.
  @State private var usageHover = UsageHoverController()
  private var shadowReach: CGFloat {
    AppRailScrollMetrics.shadowReach(of: AppRailScrollMetrics.activeElevation)
  }

  var body: some View {
    VStack(spacing: CGFloat(AppRailScrollMetrics.columnSpacing)) {
      // Only the destinations scroll. In a window too short for all of them the list ends on a
      // whole item, and the usage rings and the gear below it keep their place at every height.
      GeometryReader { viewport in
        let listHeight = CGFloat(
          AppRailScrollMetrics.listHeight(
            available: Double(viewport.size.height), content: Double(contentHeight),
            itemCount: items.count, itemHeight: Double(MacPaneLayoutMetrics.railButtonSize),
            spacing: AppRailScrollMetrics.columnSpacing, inset: Double(shadowReach)))
        ScrollView(.vertical) {
          itemColumn(listHeight: listHeight)
            // The rail's own width, whatever the scroll view leaves of it: the items stand in
            // the column the rings and the gear stand in.
            .frame(width: MacPaneLayoutMetrics.railWidth)
            // The active item's shadow reaches past its button: the list keeps that room inside
            // its clip, so an item that scrolls away never draws over the rings or the top bar.
            .padding(.vertical, shadowReach)
            .onGeometryChange(for: CGFloat.self) {
              $0.size.height
            } action: {
              contentHeight = $0
            }
        }
        .scrollPosition($position)
        .scrollIndicators(.hidden)
        .onScrollGeometryChange(for: CGFloat.self) {
          $0.contentOffset.y
        } action: { _, offset in
          scrollOffset = offset
        }
        // "Show scroll bars: Always" ignores `scrollIndicators`: the scroller is taken off.
        .overlayScrollersWithin(hiding: .vertical)
        .frame(height: listHeight)
        // The list's last `shadowReach` points fade out, so the shadow of the active item that
        // the clip cuts there ends softly and not on a hard line.
        .mask(shadowFade(listHeight: listHeight))
        // The active item is always in view: choosing a destination by keyboard or resizing
        // the window to a height that hid it scrolls the list to it.
        .onAppear { reveal(destination, listHeight: listHeight) }
        .onChange(of: destination) { _, now in reveal(now, listHeight: listHeight) }
        .onChange(of: listHeight) { reveal(destination, listHeight: listHeight) }
        // An ssh machine hides the web and pairing items: the active one may move or vanish.
        .onChange(of: items.count) { reveal(destination, listHeight: listHeight) }
      }
      if !client.usage.readings.isEmpty {
        Rectangle()
          .fill(MacTheme.border)
          .frame(
            width: DesignTokens.Layout.railDividerWidth,
            height: CGFloat(AppRailScrollMetrics.dividerHeight)
          )
          .padding(.vertical, CGFloat(AppRailScrollMetrics.dividerPadding))
        ForEach(client.usage.readings, id: \.provider) { reading in
          UsageRing(reading: reading, hover: usageHover, onDetails: onUsageDetails)
        }
      }
      AppRailButton(
        glyph: .system("gearshape"), label: "Settings", selected: false,
        hasUpdate: updates.presentation.badge, action: onSettings)
    }
    .padding(.vertical, CGFloat(AppRailScrollMetrics.verticalPadding))
    .frame(width: MacPaneLayoutMetrics.railWidth)
    .frame(maxHeight: .infinity)
    .accessibilityIdentifier("app-bar")
  }

  /// Scrolls the list to a row-aligned offset that shows the active item whole, clear of the
  /// fade at the list's end (`AppRailScrollMetrics.revealOffset`), when it is not already.
  private func reveal(_ destination: WorkspaceDestination, listHeight: CGFloat) {
    guard let index = items.firstIndex(where: { $0.destination == destination }),
      let offset = AppRailScrollMetrics.revealOffset(
        itemIndex: index, itemCount: items.count, scrollOffset: Double(scrollOffset),
        listHeight: Double(listHeight), itemHeight: Double(MacPaneLayoutMetrics.railButtonSize),
        spacing: AppRailScrollMetrics.columnSpacing, inset: Double(shadowReach))
    else { return }
    position.scrollTo(y: CGFloat(offset))
  }

  /// Opaque down to the last `shadowReach` points of the list, then clear at its edge.
  private func shadowFade(listHeight: CGFloat) -> some View {
    let start = listHeight > shadowReach ? 1 - shadowReach / listHeight : 1
    return LinearGradient(
      stops: [
        .init(color: MacTheme.ink, location: start),
        .init(color: MacTheme.ink.opacity(0), location: 1),
      ],
      startPoint: .top, endPoint: .bottom)
  }

  private func itemColumn(listHeight: CGFloat) -> some View {
    VStack(spacing: CGFloat(AppRailScrollMetrics.columnSpacing)) {
      ForEach(Array(items.enumerated()), id: \.element.destination) { index, item in
        AppRailButton(
          glyph: item.glyph,
          label: item.label,
          selected: destination == item.destination,
          raised: AppRailScrollMetrics.showsRaisedSurface(
            itemIndex: index, scrollOffset: Double(scrollOffset), listHeight: Double(listHeight),
            itemHeight: Double(MacPaneLayoutMetrics.railButtonSize),
            spacing: AppRailScrollMetrics.columnSpacing, inset: Double(shadowReach)),
          badgeCount: item.destination == .agents ? client.agentWaitingTotal : 0,
          isWorking: item.destination == .agents && client.agentWorking,
          action: { onSelect(item.destination) }
        )
      }
    }
  }

  private var items: [AppRailItem] {
    allItems.filter { client.allowsDestination($0.destination) }
  }

  private var allItems: [AppRailItem] {
    [
      AppRailItem(destination: .agents, glyph: .system("cpu"), label: "Agents"),
      AppRailItem(destination: .editor, glyph: .system("doc.text"), label: "Editor"),
      AppRailItem(destination: .web, glyph: .system("globe"), label: "Web"),
      AppRailItem(destination: .tasks, glyph: .system("checklist"), label: "Tasks"),
      AppRailItem(destination: .terminal, glyph: .system("terminal"), label: "Terminal"),
      AppRailItem(destination: .phone, glyph: .system("iphone"), label: "iPhone"),
      AppRailItem(destination: .texts, glyph: .writing, label: "Texts"),
      AppRailItem(
        destination: .presentations, glyph: .system("rectangle.on.rectangle"),
        label: "Presentations"),
      AppRailItem(
        destination: .screenplays, glyph: .system("movieclapper"), label: "Screenplays"),
    ]
  }
}

private struct AppRailItem {
  let destination: WorkspaceDestination
  let glyph: AppRailGlyph
  let label: String
}

private enum AppRailGlyph {
  case system(String)
  case writing
}

private struct AppRailButton: View {
  let glyph: AppRailGlyph
  let label: String
  let selected: Bool
  /// False for an item the list scrolled out of sight: its shadows would still show at the edge.
  var raised = true
  var badgeCount = 0
  var isWorking = false
  /// A newer Soyeht is published (ADR 0122): the dot of a working agent, in the same corner.
  var hasUpdate = false
  let action: () -> Void

  var body: some View {
    Button(action: action) {
      railGlyph
        .foregroundStyle(selected ? MacTheme.ink : MacTheme.secondary)
        .frame(
          width: MacPaneLayoutMetrics.railButtonSize, height: MacPaneLayoutMetrics.railButtonSize
        )
        .overlay(alignment: .topTrailing) {
          if badgeCount > 0 {
            AgentAttentionBadge(count: badgeCount)
          } else if isWorking || hasUpdate {
            AgentWorkingDot().padding(MacTheme.Space.x2)
          }
        }
        .background {
          // The active item is one of the two raised surfaces of the chrome (the pane shells are
          // the other); every other item is flat.
          if selected && raised {
            Color.clear.neoRaised(
              radius: MacTheme.Radius.compact,
              elevation: MacTheme.Elevation(AppRailScrollMetrics.activeElevation))
          }
        }
        .contentShape(Rectangle())
    }
    .paletteFocusRing(
      RoundedRectangle(cornerRadius: MacTheme.Radius.compact, style: .continuous)
    )
    .help(label)
    .accessibilityLabel(
      badgeCount > 0
        ? "\(label), \(AgentAttentionPolicy.waitingLabel(count: badgeCount))"
        : isWorking ? "\(label), agents working" : hasUpdate ? "\(label), update available" : label
    )
    .accessibilityAddTraits(selected ? .isSelected : [])
    .accessibilityIdentifier("app-bar-\(label.lowercased())")
  }

  @ViewBuilder private var railGlyph: some View {
    switch glyph {
    case .system(let name):
      Image(systemName: name)
        .font(.system(size: DesignTokens.Glyph.rail, weight: .medium))
    case .writing:
      WritingQuillGlyph()
        .stroke(style: StrokeStyle(lineWidth: 1.6, lineCap: .round, lineJoin: .round))
        .frame(width: 19, height: 19)
    }
  }
}

private struct WritingQuillGlyph: Shape {
  func path(in rect: CGRect) -> Path {
    let point: (CGFloat, CGFloat) -> CGPoint = {
      CGPoint(x: rect.minX + rect.width * $0 / 20, y: rect.minY + rect.height * $1 / 20)
    }
    var path = Path()
    path.move(to: point(3, 17))
    path.addCurve(to: point(17.5, 2.5), control1: point(6, 10), control2: point(12, 3))
    path.addCurve(to: point(10, 15), control1: point(18, 8), control2: point(14, 13))
    path.addCurve(to: point(3, 17), control1: point(8, 16), control2: point(5, 16))
    path.move(to: point(3, 18))
    path.addCurve(to: point(14.8, 5.2), control1: point(7, 13), control2: point(11, 9))
    path.move(to: point(7.2, 12.4))
    path.addLine(to: point(5.2, 10.4))
    path.move(to: point(10.2, 9.2))
    path.addLine(to: point(7.8, 7.2))
    path.move(to: point(11.5, 8))
    path.addLine(to: point(14.2, 8.5))
    path.move(to: point(8.8, 11))
    path.addLine(to: point(11.2, 11.4))
    return path
  }
}

struct AgentAttentionBadge: View {
  let count: Int
  /// What a screen reader says; the requests waiting unless the badge counts something else.
  var label: String?

  var body: some View {
    Text(count, format: .number)
      .font(MacTheme.chrome(MacTheme.TypeScale.micro, weight: .bold))
      .foregroundStyle(MacTheme.ink)
      .padding(.horizontal, MacTheme.Space.x6).padding(.vertical, MacTheme.Space.x2)
      .background(MacTheme.warning, in: Capsule())
      .accessibilityLabel(label ?? AgentAttentionPolicy.waitingLabel(count: count))
  }
}

struct AgentWorkingDot: View {
  var body: some View {
    Circle().fill(MacTheme.accent).frame(width: MacTheme.Space.x7, height: MacTheme.Space.x7)
      .accessibilityLabel("Agents working")
  }
}

extension EngineClient {
  /// A machine reached by `ssh` has no pairing and draws no web page here (contract 22, section 3
  /// and 7).
  func allowsDestination(_ destination: WorkspaceDestination) -> Bool {
    switch destination {
    case .phone: canOpenPairing
    case .web: !remote.isRemote
    default: true
    }
  }
}
