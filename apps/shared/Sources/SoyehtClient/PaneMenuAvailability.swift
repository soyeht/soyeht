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

  public init() {}

  /// The one rule, for the menu and for the window's own handling of the pane commands.
  public var isEnabled: Bool {
    facts?.showsFreePanes == true && !needsYou && !sheet && !minimized
  }

  /// A click inside a pane selects it, so that a command acts on the pane the person is working
  /// in, whatever drew what is under the pointer: a text view, a terminal and a web view keep
  /// their clicks. Not while something of the window is over the panes: that click is its own.
  ///
  /// `point`, `bounds` and `visible` are in the pane view's own coordinates. Both rectangles
  /// count: AppKit's visible rectangle reaches past the view's bounds, over the panes beside it,
  /// and the bounds reach past what a scrolled layout shows.
  public func clickSelectsPane(
    at point: CGPoint, bounds: CGRect, visible: CGRect, paneShown: Bool
  ) -> Bool {
    let overlaid =
      needsYou || sheet || facts?.preferences == true || facts?.editorPalette == true
      || facts?.slideShow == true
    return paneShown && !overlaid && bounds.intersection(visible).contains(point)
  }

  public func report(_ facts: PaneWindowFacts) { self.facts = facts }

  public func reportNeedsYou(shown: Bool) { needsYou = shown }

  /// Any sheet, alert or dialog attached to the window, whoever asked for it.
  public func reportSheet(attached: Bool) { sheet = attached }

  public func report(minimized: Bool) { self.minimized = minimized }

  /// No window shows the panes, so there is nothing for a pane command to act on.
  public func windowClosed() {
    facts = nil
    needsYou = false
    sheet = false
    minimized = false
  }
}
