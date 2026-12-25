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
/// It assumes the app's single `Window` scene, whose view may be rebuilt: showing another machine
/// replaces it, and the new view can appear before the old one goes. So each reporter gives an
/// identity it keeps for as long as it lives, what it says is kept under that identity, and one that
/// goes takes back only its own. The last view to begin reporting facts is the one the window shows.
@MainActor @Observable
public final class PaneMenuAvailability {
  private struct Window {
    var facts: PaneWindowFacts?
    var sheet = false
    var minimized = false
  }
  private var windows: [UUID: Window] = [:]
  private var shownWindow: UUID?
  private var needsYou: Set<UUID> = []
  /// What each view says of "Move to…", in the order they began: the last is the window's.
  private var moves: [(owner: UUID, entry: MoveMenuEntry?)] = []
  // Read when a click falls, drawn by no view.
  @ObservationIgnored private var workingSince: [UUID: TimeInterval] = [:]
  @ObservationIgnored private var covers: [UUID: (name: String, frame: CGRect)] = [:]

  public init() {}

  private var window: Window { shownWindow.flatMap { windows[$0] } ?? Window() }

  /// The one rule, for the menu and for the window's own handling of the pane commands.
  public var isEnabled: Bool {
    let window = window
    return window.facts?.showsFreePanes == true && needsYou.isEmpty && !window.sheet
      && !window.minimized
  }

  /// "Move to…" acts where the pane commands do, and only on a pane that can move (contract 26).
  public var offersMove: Bool { isEnabled && moves.last?.entry == .enabled }

  /// Why "Move to…" is dimmed where the pane commands act; none when it is not, or nothing says why.
  public var moveReason: String? {
    guard isEnabled, case .disabled(let reason) = moves.last?.entry else { return nil }
    return reason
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
    let window = window
    let facts = window.facts
    let overlaid =
      !needsYou.isEmpty || window.sheet || facts?.preferences == true
      || facts?.editorPalette == true || facts?.slideShow == true
      || covers.values.contains { $0.frame.contains(click.inWindow) }
    let since = shownWindow.flatMap { workingSince[$0] }
    let working = click.intoField || since.map { click.time >= $0 } == true
    return paneShown && working && !overlaid
      && click.bounds.intersection(click.visible).contains(click.point)
  }

  /// The first facts of a view make it the one the window shows. Later ones do not: a view being
  /// replaced may still have something to say.
  public func report(_ facts: PaneWindowFacts, by owner: UUID) {
    if windows[owner]?.facts == nil { shownWindow = owner }
    windows[owner, default: Window()].facts = facts
  }

  public func reportNeedsYou(shown: Bool, by owner: UUID) {
    if shown { needsYou.insert(owner) } else { needsYou.remove(owner) }
  }

  /// The item "Move to…" for the selected pane (`MoveSheetEntry.menu`); none when no pane is.
  /// A view being replaced may still have something to say, and it is not the window's any more.
  public func reportMove(_ entry: MoveMenuEntry?, by owner: UUID) {
    if let index = moves.firstIndex(where: { $0.owner == owner }) {
      moves[index].entry = entry
    } else {
      moves.append((owner, entry))
    }
  }

  /// The view of `owner`, which reported the item "Move to…", is gone.
  public func moveReportEnded(by owner: UUID) { moves.removeAll { $0.owner == owner } }

  /// Any sheet, alert or dialog attached to the window, whoever asked for it.
  public func reportSheet(attached: Bool, by owner: UUID) {
    windows[owner, default: Window()].sheet = attached
  }

  public func report(minimized: Bool, by owner: UUID) {
    windows[owner, default: Window()].minimized = minimized
  }

  /// Whether the window is the application's main one and the application is active, told as
  /// either changes. The person works in the window while both hold (a popover over it takes only
  /// the key), since the report that made both true: a repeated report does not move that time.
  public func reportWindow(
    main: Bool, appActive: Bool, at time: TimeInterval, by owner: UUID
  ) {
    guard main && appActive else {
      workingSince[owner] = nil
      return
    }
    if workingSince[owner] == nil { workingSince[owner] = time }
  }

  /// What is drawn over the pane cards without holding the commands (the rail over a narrow
  /// window, a floating notice), from the window's top left corner; `.null` once it is gone. The
  /// name is for whoever reads this: two covers of one name are two covers.
  public func reportCover(_ name: String, frame: CGRect, by owner: UUID) {
    covers[owner] = frame.isNull ? nil : (name, frame)
  }

  /// The view of `owner` is gone. When it is the one the window showed, no window shows the panes
  /// and there is nothing for a pane command to act on. Needs You and the covers stay: each view
  /// takes its own back as it goes, and a cover that lives on does not report again.
  public func windowClosed(by owner: UUID) {
    windows[owner] = nil
    workingSince[owner] = nil
    if shownWindow == owner { shownWindow = nil }
  }
}
