import AppKit
import SoyehtClient
import SoyehtProtocol
import SwiftUI

private struct AgentPaneHydrationTaskKey: Equatable {
  let connectionRevision: UInt64
  let isVisible: Bool
}

/// One pane of the grid: the editor, a writing pane, or a header over the pane's body, with the
/// drag-and-drop target, the context menu and the loop panel around it.
struct PaneCard: View {
  @Bindable var client: EngineClient
  let webHost: MacWebHost
  let pane: Pane
  let tint: Color
  let onClose: (String) -> Void
  let onTasks: () -> Void
  let onSplit: (String, PaneSplitAxis) -> Void
  let interaction: PaneLayoutInteractionState?
  let companionLinked: Bool
  let isVisible: Bool
  let cardWidth: CGFloat
  let dropTargetSize: CGSize?
  let onPaneDrop: (String, String, PaneLayoutDropZone) -> Void
  @State private var showingAutomation = false
  @State private var actionsMenu: [FloatingMenuChoice]?
  @State private var capture = PaneExperimentCapture()
  @Environment(PaneMenuAvailability.self) private var menu

  var body: some View {
    Group {
      if pane.mode == .editor {
        EditorPaneView(
          client: client, pane: pane, headerDrag: dragConfiguration,
          projectPanelFits: MacPaneLayoutMetrics.editorShowsProjectPanel(cardWidth: cardWidth),
          isVisible: isVisible)
      } else if pane.mode == .writing, pane.writingKind == .text {
        WritingTextPane(
          client: client, pane: pane, headerDrag: dragConfiguration,
          companionLinked: companionLinked, onSplit: onSplit,
          layoutActionsDisabled: interaction?.blocksLayoutActions == true)
      } else if pane.mode == .writing, pane.writingKind == .presentation {
        WritingPresentationPane(
          client: client, pane: pane, headerDrag: dragConfiguration,
          companionLinked: companionLinked, onSplit: onSplit,
          layoutActionsDisabled: interaction?.blocksLayoutActions == true)
      } else if pane.mode == .writing, pane.writingKind == .screenplay {
        WritingScreenplayPane(
          client: client, pane: pane, headerDrag: dragConfiguration,
          companionLinked: companionLinked, onSplit: onSplit,
          layoutActionsDisabled: interaction?.blocksLayoutActions == true)
      } else {
        VStack(spacing: PaneLayoutContentMetrics.paneStackSpacing) {
          PaneCardHeader(
            client: client, pane: pane, cardWidth: cardWidth, companionLinked: companionLinked,
            interaction: interaction, dragConfiguration: dragConfiguration, capture: capture,
            showingAutomation: $showingAutomation, actionsMenu: $actionsMenu,
            onTasks: onTasks, onSplit: onSplit, onClose: onClose)
          PaneCardBody(
            client: client, webHost: webHost, pane: pane, isVisible: isVisible,
            onTasks: onTasks)
        }
        .padding(PaneLayoutContentMetrics.paneCardInset)
        .paneShell()
      }
    }
    .paneKeyboard(of: pane.paneId, in: client, shown: isVisible)
    .contentShape(RoundedRectangle(cornerRadius: MacTheme.Radius.card))
    .overlay {
      if pane.mode == .agent {
        AgentMessageFlowGlow(flows: client.messageFlows, paneId: pane.paneId)
      }
    }
    .task(
      id: AgentPaneHydrationTaskKey(
        connectionRevision: client.connectionRevision, isVisible: isVisible
      )
    ) {
      guard pane.mode == .agent else { return }
      await client.hydratePresentedAgentPanes([
        PresentedPane(paneId: pane.paneId, isVisible: isVisible)
      ])
    }
    .background(
      PaneClickReader(shown: isVisible) { [menu, client, paneId = pane.paneId] click, shown in
        if menu.clickSelectsPane(click, paneShown: shown) { client.selectByClick(paneId) }
      }
    )
    .dropTarget(of: PaneDragTransfer.acceptedTypes, delegate: dropDelegate)
    .overlay(alignment: .topLeading) {
      if let interaction, interaction.paneSource != nil, let dropTargetSize {
        PaneDropZonesOverlay(
          paneId: pane.paneId, size: dropTargetSize,
          selected: interaction.dropTarget?.paneId == pane.paneId
            ? interaction.dropTarget?.zone : nil)
      }
    }
    .contextMenu { Button("Close pane", role: .destructive) { onClose(pane.paneId) } }
    .experimentCaptureDialogs(capture, pane: pane, client: client)
    .overlay(alignment: .topTrailing) {
      if showingAutomation {
        cardPanel { PaneAutomationPanel(client: client, pane: pane) { showingAutomation = false } }
      } else if let choices = actionsMenu {
        cardPanel { FloatingMenuOverlay(choices: choices) { actionsMenu = nil } }
      }
    }
    .zIndex(showingAutomation || actionsMenu != nil ? 20 : 0)
    .onChange(of: isVisible) { _, visible in
      if !visible { actionsMenu = nil }
    }
  }

  /// A panel a header control opens, over the card and inside it, under the header's trailing edge.
  @ViewBuilder private func cardPanel<Panel: View>(@ViewBuilder _ panel: () -> Panel) -> some View {
    panel()
      .coversPanes("card-panel-\(pane.paneId)")
      .offset(x: -6, y: 38)
      .transition(.scale(scale: 0.98, anchor: .topTrailing).combined(with: .opacity))
      .zIndex(20)
  }

  /// Nil while the panes cannot be moved: zoomed, beside the new pane chooser, in a slide show.
  private var dropDelegate: PaneLayoutPaneDropDelegate? {
    guard let interaction, let dropTargetSize else { return nil }
    return PaneLayoutPaneDropDelegate(
      interaction: interaction, workspaceId: pane.workspaceId, targetPaneId: pane.paneId,
      targetSize: dropTargetSize, onPaneDrop: onPaneDrop)
  }

  private var dragConfiguration: PaneHeaderDragConfiguration? {
    guard let interaction else { return nil }
    return PaneHeaderDragConfiguration(
      interaction: interaction, workspaceId: pane.workspaceId, paneId: pane.paneId,
      title: pane.name, tint: tint)
  }
}

/// Tells the card where each click of the window fell. A local monitor and not a gesture, because
/// a text view, a terminal and a web view keep their clicks. It watches no key event.
private struct PaneClickReader: NSViewRepresentable {
  let shown: Bool
  let clicked: ReaderView.Click

  func makeNSView(context: Context) -> ReaderView { ReaderView() }

  func updateNSView(_ view: ReaderView, context: Context) {
    view.shown = shown
    view.clicked = clicked
  }

  static func dismantleNSView(_ view: ReaderView, coordinator: Void) { view.stop() }

  final class ReaderView: NSView {
    typealias Click = (_ click: PaneClick, _ shown: Bool) -> Void
    var shown = false
    var clicked: Click?
    private var monitor: Any?

    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override func viewDidMoveToWindow() {
      super.viewDidMoveToWindow()
      if window == nil { stop() } else { start() }
    }

    private func start() {
      guard monitor == nil else { return }
      monitor = NSEvent.addLocalMonitorForEvents(
        matching: [.leftMouseDown, .rightMouseDown, .otherMouseDown]
      ) { [weak self] event in
        if let self, event.window === window, let content = window?.contentView {
          let location = event.locationInWindow
          let click = PaneClick(
            point: convert(location, from: nil), bounds: bounds, visible: visibleRect,
            inWindow: CGPoint(x: location.x, y: content.bounds.height - location.y),
            time: event.timestamp,
            intoField: takesKeyboardAtOnce(content.hitTest(location), event))
          clicked?(click, shown)
        }
        return event
      }
    }

    /// A field of SwiftUI's (the composer) accepts the first mouse; a text view does not.
    private func takesKeyboardAtOnce(_ view: NSView?, _ event: NSEvent) -> Bool {
      let editable = (view as? NSTextField)?.isEditable ?? (view as? NSTextView)?.isEditable
      return editable == true && view?.acceptsFirstMouse(for: event) == true
    }

    func stop() {
      if let monitor { NSEvent.removeMonitor(monitor) }
      monitor = nil
    }
  }
}
