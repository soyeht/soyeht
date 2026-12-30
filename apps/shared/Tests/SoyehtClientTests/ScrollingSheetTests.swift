#if os(macOS)
  import AppKit
  import SoyehtProtocol
  import SwiftUI
  import Testing

  @testable import SoyehtClient

  private struct Marker: NSViewRepresentable {
    let view: NSView
    func makeNSView(context: Context) -> NSView { view }
    func updateNSView(_ view: NSView, context: Context) {}
  }

  /// How tall the sheet is, and how far its footer's bottom is from the sheet's, for fields 600 tall.
  @MainActor private func drawn(heightLimit: Double?) async -> (height: CGFloat, below: CGFloat) {
    let footer = NSView()
    let sheet = ScrollingSheet(
      heightLimit: heightLimit, spacing: 10,
      insets: EdgeInsets(top: 20, leading: 20, bottom: 20, trailing: 20)
    ) {
      Color.clear.frame(height: 40)
    } fields: {
      Color.clear.frame(height: 600)
    } footer: {
      Marker(view: footer).frame(height: 30)
    }
    .frame(width: 400)
    let host = NSHostingView(rootView: sheet)
    host.frame.size = host.fittingSize
    let window = NSWindow(
      contentRect: host.frame, styleMask: [.titled], backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    defer { window.close() }
    window.contentView = host
    #expect(
      await settles(within: 10000) {
        host.layoutSubtreeIfNeeded()
        return footer.window != nil && footer.frame.height == 30
      })
    let frame = footer.convert(footer.bounds, to: host)
    return (host.fittingSize.height, host.isFlipped ? host.bounds.maxY - frame.maxY : frame.minY)
  }

  /// The new task sheet in a window 614 tall, in the shortest one, and with room to spare.
  @MainActor @Test func aSheetTallerThanTheWindowScrollsAndKeepsItsFooter() async throws {
    let policy = MacSheetLayoutPolicy()
    for window in [614.0, 375] {
      let plan = policy.plan(for: .newTask, available: PaneLayoutSize(width: 992, height: window))
      let limit = try #require(plan.heightLimit)
      #expect(limit == window - 2 * policy.metrics.windowInset)
      let sheet = await drawn(heightLimit: limit)
      #expect(sheet.height == limit && sheet.below == 20, "\(window)")
    }
    for limit in [nil, 1200.0] {
      let sheet = await drawn(heightLimit: limit)
      #expect(
        sheet.height == 730 && sheet.below == 20,
        "as tall as its three parts, the gaps and the insets")
    }
  }

  @Test func onlyASheetAsTallAsItsContentHasAHeightLimit() {
    let policy = MacSheetLayoutPolicy()
    let room = PaneLayoutSize(width: 992, height: 614)
    for kind in MacSheetKind.allCases {
      let plan = policy.plan(for: kind, available: room)
      #expect((plan.heightLimit == nil) == (plan.height != nil), "\(kind)")
      #expect(policy.plan(for: kind, available: nil).heightLimit == nil)
    }
  }

  @MainActor @Test func harnessRaceSheetCapsHeightToLimitAndGrowsWithoutOne() {
    let client = PaneInteriorFixture.client()
    client.harnesses = (1...8).map { index in
      HarnessInfo(
        id: "h\(index)", name: "Harness \(index)", available: true, installed: true,
        capabilities: [], options: [], authMethods: [],
        setupState: HarnessSetupState(rawValue: "ready"))
    }
    func height(limit: Double?) -> CGFloat {
      let sheet = HarnessRaceSheet(
        client: client, workspaceId: "w", prompt: "Compare two approaches",
        style: .standard, heightLimit: limit, started: {})
      return NSHostingController(rootView: sheet)
        .sizeThatFits(in: CGSize(width: 400, height: 10_000)).height
    }
    let full = height(limit: nil)
    let capped = height(limit: 300)
    #expect(full > 350)
    #expect(capped <= 300.5)
  }
#endif
