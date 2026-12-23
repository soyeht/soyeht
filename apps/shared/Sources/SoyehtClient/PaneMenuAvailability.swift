import Foundation
import Observation

/// What a window says about itself for the pane commands. The window states the facts; what they
/// add up to is `PaneMenuAvailability`'s to say.
public struct PaneWindowFacts: Equatable, Sendable {
  public var destination: WorkspaceDestination
  public var pairing = false
  public var preferences = false
  public var closingPane = false
  public var closingWorkspace = false
  public var revokingDevice = false
  public var slideShow = false
  public var editorPalette = false
  /// The chooser of a new pane is drawn among the panes.
  public var newPaneChooser = false

  public init(destination: WorkspaceDestination) { self.destination = destination }

  /// The panes are on screen, and nothing of the window's is over them or being chosen among them.
  fileprivate var showsFreePanes: Bool {
    let inTheWay = [
      pairing, preferences, closingPane, closingWorkspace, revokingDevice, slideShow,
      editorPalette, newPaneChooser,
    ]
    return destination == .agents && !inTheWay.contains(true)
  }
}

/// One mouse-down of the window, as a pane's view saw it.
public struct PaneClick: Sendable {
  /// Where it fell and what the view covers and shows, in the view's own coordinates.
  public var point: CGPoint
  public var bounds: CGRect
  public var visible: CGRect
  /// Where it fell in the window, from the top left corner.
  public var inWindow: CGPoint
  /// When, in seconds since the system started.
  public var time: TimeInterval
  /// Whether it fell into a text field that takes even the click which brings the window forward,
  /// and the keyboard with it.
  public var intoField: Bool

  public init(
    point: CGPoint, bounds: CGRect, visible: CGRect, inWindow: CGPoint, time: TimeInterval,
    intoField: Bool = false
  ) {
    self.point = point
    self.bounds = bounds
    self.visible = visible
    self.inWindow = inWindow
    self.time = time
    self.intoField = intoField
  }
}

/// Whether the Mac's pane commands act (ADR 0183), and whether a click selects the pane under it.
/// Both are facts about the window, which the window reports here. None goes through SwiftUI's
/// focus system, so what has the keyboard (the code editor, a terminal, a text field) cannot grey
/// the menu.
///
/// It assumes the app's single `Window` scene: one window reports here, and a second one would
/// overwrite what the first said.
@MainActor @Observable
public final class PaneMenuAvailability {
  private var facts: PaneWindowFacts?
  private var needsYou = false
  private var sheet = false
  private var minimized = false
  // Read when a click falls, drawn by no view.
  @ObservationIgnored private var workingSince: TimeInterval?
  @ObservationIgnored private var covers: [String: CGRect] = [:]

  public init() {}

  /// The one rule, for the menu and for the window's own handling of the pane commands.
  public var isEnabled: Bool {
    facts?.showsFreePanes == true && !needsYou && !sheet && !minimized
  }

  /// A click inside a pane selects it, so that a command acts on the pane the person is working
  /// in, whatever drew what is under the pointer: a text view, a terminal and a web view keep
  /// their clicks. Not while something of the window is over the pane: that click is its own. Nor
  /// the click that brought the window forward, since a text view refuses it and the keyboard stays
  /// where it was, unless it fell into a field that takes it: the selection follows the keyboard.
  ///
  /// Both of the view's rectangles count: AppKit's visible rectangle reaches past the view's
  /// bounds, over the panes beside it, and the bounds reach past what a scrolled layout shows.
  public func clickSelectsPane(_ click: PaneClick, paneShown: Bool) -> Bool {
    let overlaid =
      needsYou || sheet || facts?.preferences == true || facts?.editorPalette == true
      || facts?.slideShow == true || covers.values.contains { $0.contains(click.inWindow) }
    let working = click.intoField || workingSince.map { click.time >= $0 } == true
    return paneShown && working && !overlaid
      && click.bounds.intersection(click.visible).contains(click.point)
  }

  public func report(_ facts: PaneWindowFacts) { self.facts = facts }

  public func reportNeedsYou(shown: Bool) { needsYou = shown }

  /// Any sheet, alert or dialog attached to the window, whoever asked for it.
  public func reportSheet(attached: Bool) { sheet = attached }

  public func report(minimized: Bool) { self.minimized = minimized }

  /// Whether the window is the application's main one and the application is active, told as
  /// either changes. The person works in the window while both hold (a popover over it takes only
  /// the key), since the report that made both true: a repeated report does not move that time.
  public func reportWindow(main: Bool, appActive: Bool, at time: TimeInterval) {
    guard main && appActive else {
      workingSince = nil
      return
    }
    if workingSince == nil { workingSince = time }
  }

  /// What is drawn over the pane cards without holding the commands (the rail over a narrow
  /// window, a floating notice), from the window's top left corner; `.null` once it is gone.
  public func reportCover(_ name: String, frame: CGRect) { covers[name] = frame }

  /// No window shows the panes, so there is nothing for a pane command to act on. The covers stay:
  /// each view takes its own back as it goes, and one that lives on does not report again.
  public func windowClosed() {
    facts = nil
    needsYou = false
    sheet = false
    minimized = false
    workingSince = nil
  }
}
