import Foundation
import Observation
import SoyehtProtocol

#if os(macOS)
  import AppKit
#endif

/// What a window says about itself for the pane commands. The window states the facts; what they
/// add up to is `PaneMenuAvailability`'s to say.
public struct PaneWindowFacts: Equatable, Sendable {
  public var destination: WorkspaceDestination
  public var pairing = false
  public var closingPane = false
  public var closingWorkspace = false
  public var revokingDevice = false
  /// The engine whose panes the window shows answers.
  public var engineAnswers = false
  /// The workspace shown has a pane.
  public var hasPanes = false
  /// How many workspaces the engine in view has open.
  public var workspaceCount = 0
  /// The pane the person works in, when it is one of the workspace shown.
  public var selectedPaneId: String?
  /// Destinations the engine in view does not offer.
  public var unavailableDestinations: Set<WorkspaceDestination> = []

  public init(destination: WorkspaceDestination) { self.destination = destination }

  /// The window asked for a sheet or an alert, which AppKit attaches a moment later.
  fileprivate var asksForSheet: Bool {
    pairing || closingPane || closingWorkspace || revokingDevice
  }

  /// The names of what it asked for, for the log.
  fileprivate var askedSheets: String {
    let sheets = [
      ("pairing", pairing), ("closingPane", closingPane), ("closingWorkspace", closingWorkspace),
      ("revokingDevice", revokingDevice),
    ]
    return sheets.filter { $0.1 }.map { $0.0 }.joined(separator: ",")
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

/// What is over the panes of the Mac's window (ADR 0225), and what follows from it: who has the
/// keyboard, which commands act (ADR 0183), and whether a click selects the pane under it. The
/// overlays are opened and closed here, and the window draws the ones that are up; the rest are
/// facts the window reports. None goes through SwiftUI's focus system, so what has the keyboard
/// (the code editor, a terminal, a text field) cannot grey the menu.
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
  /// The overlay over the whole window. The window draws this one and no other.
  public private(set) var overlay: WindowOverlay?
  /// The form of a new pane is up, among the panes; an overlay may come over it.
  public private(set) var newPaneForm = false
  /// The form of a new pane is waiting for the engine and cannot be closed yet.
  public private(set) var newPaneCreating = false
  /// The person clicked in a pane beside the form: the keyboard is there until they go back.
  private var formGaveKeyboard = false
  /// The pane that was selected when each overlay opened.
  @ObservationIgnored private var paneUnder: [WindowOverlay: String] = [:]
  /// The pane closed last from where the person types, until its close is done.
  @ObservationIgnored private var closingPane: String?
  @ObservationIgnored weak var keyboard: (any OverlayKeyboard)?
  #if os(macOS)
    /// The views under and over the content of each overlay that is up.
    @ObservationIgnored let overlayEdges = NSMapTable<NSString, NSView>.strongToWeakObjects()
  #endif
  /// What each view says of "Move to…", in the order they began: the last is the window's.
  private var moves: [(owner: UUID, entry: MoveMenuEntry?)] = []
  // Read when a click falls, drawn by no view.
  @ObservationIgnored private var workingSince: [UUID: TimeInterval] = [:]
  @ObservationIgnored private var covers: [UUID: (name: String, frame: CGRect)] = [:]

  /// How long the window waits for a sheet or a field that was asked for. The longest wait for a field
  /// seen on screen was 0.6 s.
  private static let waitLimit = Duration.seconds(2)
  /// Returns when the time has passed; throws when it is cancelled.
  @ObservationIgnored private let wait: @Sendable (Duration) async throws -> Void
  /// Ends the wait for a sheet. It stays once it has, until the window asks again or asks no more.
  @ObservationIgnored private var sheetLimit: Task<Void, Never>?
  /// The window still says it asked for a sheet, and has waited for it long enough.
  private var sheetNeverCame = false

  /// Time the computer slept is no wait.
  public convenience init() {
    self.init(wait: { try await Task.sleep(for: $0, clock: .suspending) })
  }

  /// A test passes a clock of its own.
  init(wait: @escaping @Sendable (Duration) async throws -> Void) { self.wait = wait }

  /// Runs `work` when what the window waits for is late, unless the task is cancelled first.
  func whenLate(_ work: @escaping @MainActor () -> Void) -> Task<Void, Never> {
    Task { [wait] in
      do { try await wait(Self.waitLimit) } catch { return }
      if !Task.isCancelled { work() }
    }
  }

  private var window: Window { shownWindow.flatMap { windows[$0] } ?? Window() }

  /// The panes are what the window shows and nothing is over them. What a command needs besides is
  /// `allows(_:)`.
  public var isEnabled: Bool {
    window.facts?.destination == .agents && !windowCovered && !newPaneForm && !window.minimized
  }

  /// Whether one pane command can do something: read by its menu item, by its key and by what
  /// carries it out. What the engine in view carries out needs its answer. The focus and the zoom are
  /// the window's own, over panes that stay drawn through a lost connection; with no pane selected,
  /// the next and the previous one are the first and the last.
  public func allows(_ command: PaneShortcut) -> Bool {
    guard let facts = window.facts, !windowCovered, !newPaneForm, !window.minimized else {
      return false
    }
    if command == .nextWorkspace || command == .previousWorkspace {
      return facts.workspaceCount > 1
    }
    guard facts.destination == .agents else { return false }
    return switch command {
    case .newPane: engineAnswers
    case .splitRight, .splitDown, .closePane: engineAnswers && facts.selectedPaneId != nil
    case .nextPane, .previousPane: facts.hasPanes
    case .focusLeft, .focusRight, .focusUp, .focusDown, .zoomPane: facts.selectedPaneId != nil
    case .nextWorkspace, .previousWorkspace: false
    }
  }

  /// Whether the engine in view answers. A button that is no pane command (the top bar's "+", the
  /// empty grid's) asks only this.
  public var engineAnswers: Bool { window.facts?.engineAnswers == true }

  /// Why no pane can open while the engine in view does not answer.
  public var newPaneRefusal: String? { engineAnswers ? nil : Self.waitsForEngine }
  nonisolated static let waitsForEngine = "Reconnecting to the engine…"

  var selectedPaneId: String? { window.facts?.selectedPaneId }

  /// A sheet was asked for, and may still come. One that comes late holds the window as any does.
  var asksForSheet: Bool { window.facts?.asksForSheet == true && !sheetNeverCame }

  private var underSheet: Bool { window.sheet || asksForSheet }

  /// Something is over the whole window: an overlay, or a sheet, an alert or a dialog.
  private var windowCovered: Bool { overlay != nil || underSheet }

  /// The overlay that has the keyboard: the topmost. A sheet over it has a window of its own.
  public var keyboardOverlay: WindowOverlay? {
    overlay ?? (newPaneForm && !formGaveKeyboard ? .newPane : nil)
  }

  /// Whether what is typed, pasted or said may reach a pane: only while nothing modal is up.
  public var panesTakeKeys: Bool { keyboardOverlay == nil && !underSheet }

  /// Whether Undo and Redo go where AppKit sends them. Not while an overlay has the keyboard: the
  /// panes' text views keep their history in the undo manager of the window it is in, so only the
  /// overlay's own field undoes. A sheet, also one over an overlay, has a window and a history of its
  /// own.
  public var undoIsTheWindows: Bool { keyboardOverlay == nil || window.sheet }

  /// One cover of the window at a time: with an overlay up only its own command acts, and with a
  /// sheet none. The form of a new pane covers nothing, so an overlay may open over it.
  public func allows(_ command: WindowCommand) -> Bool {
    switch command {
    case .showsOverlay(let wanted): !underSheet && (overlay ?? wanted) == wanted
    case .showsSheet, .changesWindow: !windowCovered
    case .showsDestination(let destination):
      !windowCovered && window.facts?.unavailableDestinations.contains(destination) != true
    }
  }

  private func isUp(_ wanted: WindowOverlay) -> Bool {
    wanted.coversWindow ? overlay == wanted : newPaneForm
  }

  /// Shows `wanted` over the pane that is selected (`selected` when the window has not reported it
  /// yet) and takes the keyboard from the panes at once. False when another cover is up; the form
  /// of a new pane comes up among the panes even under one.
  @discardableResult public func open(_ wanted: WindowOverlay, over selected: String? = nil) -> Bool
  {
    guard !isUp(wanted) else { return !underSheet }
    guard !wanted.coversWindow || allows(.showsOverlay(wanted)) else { return false }
    paneUnder[wanted] = selected ?? window.facts?.selectedPaneId
    if wanted.coversWindow {
      overlay = wanted
    } else {
      newPaneForm = true
      newPaneCreating = false
      formGaveKeyboard = false
    }
    keyboard?.overlayOpened(wanted)
    return true
  }

  /// Closes `closing` if it is up. The keyboard goes back to what had it, unless the person chose
  /// another pane in the overlay (`choosing`) or the selection moved under it. The chosen pane has
  /// it, also when nothing had it before.
  public func close(_ closing: WindowOverlay, choosing paneId: String? = nil) {
    guard isUp(closing) else { return }
    if closing.coversWindow {
      overlay = nil
    } else {
      newPaneForm = false
      newPaneCreating = false
    }
    let selected = paneId ?? window.facts?.selectedPaneId
    keyboard?.overlayClosed(
      closing, returning: selected == paneUnder.removeValue(forKey: closing), choosing: paneId)
  }

  public func setNewPaneCreating(_ creating: Bool) {
    newPaneCreating = newPaneForm && creating
  }

  /// Whether the person may close `overlay` (Escape, Command-W, or its close button).
  public func canClose(_ overlay: WindowOverlay) -> Bool {
    overlay != .newPane || !newPaneCreating
  }

  /// The person clicked in a pane beside the form of a new one, or went back into the form.
  func formGivesKeyboard(_ given: Bool) {
    if newPaneForm, formGaveKeyboard != given { formGaveKeyboard = given }
  }

  /// The person opened a menu a pane draws over itself. That is going to the pane, as a click in it is:
  /// the form of a new pane beside it gives the menu the keys. Whether the menu may stay: under a cover it
  /// may not.
  func paneMenuOpened() -> Bool {
    if keyboardOverlay == .newPane, !underSheet { formGivesKeyboard(true) }
    if panesTakeKeys { keyboard?.paneMenuOpened() }
    return panesTakeKeys
  }

  /// The person closed `paneId`. It is gone when what was typed is saved and the engine has answered;
  /// a key typed before that would still be written into its document.
  public func paneCloses(_ paneId: String) {
    guard paneId == window.facts?.selectedPaneId else { return }
    closingPane = paneId
    keyboard?.paneCloses()
  }

  /// The close of `paneId` is done, and no key waits for it: one typed now goes to the pane that is
  /// selected, or is heard to go nowhere.
  public func paneGone(_ paneId: String) {
    guard closingPane == paneId else { return }
    closingPane = nil
    keyboard?.paneGone()
  }

  /// Closes `paneId`, whatever its kind. It is without the keyboard only while the close is on its way:
  /// not with the connection down, and no longer than the first try that fails, though the client
  /// goes on trying and may close it yet. `question` is the one the person answered, if one was asked.
  public func closePane(
    _ paneId: String, on client: EngineClient, answered question: CloseConfirmation? = nil
  ) {
    if client.connected { paneCloses(paneId) }
    Task {
      let closed = await client.closePaneSavingEdits(
        paneId, answered: question, stalled: { paneStays(paneId) })
      if closed { paneGone(paneId) } else { paneStays(paneId) }
    }
  }

  /// The close did not go through. The tab beside it may already be the one that is shown.
  func paneStays(_ paneId: String) {
    keyboard?.paneStays(selected: paneId == window.facts?.selectedPaneId)
  }

  /// "Move to…" acts where the pane commands do, while the engine in view answers, and only on a
  /// pane that can move (contract 26).
  public var offersMove: Bool { isEnabled && engineAnswers && moves.last?.entry == .enabled }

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
    let overlaid =
      overlay != nil || window.sheet
      || covers.values.contains { $0.frame.contains(click.inWindow) }
    let since = shownWindow.flatMap { workingSince[$0] }
    let working = click.intoField || since.map { click.time >= $0 } == true
    return paneShown && working && !overlaid
      && click.bounds.intersection(click.visible).contains(click.point)
  }

  /// The first facts of a view make it the one the window shows. Later ones do not: a view being
  /// replaced may still have something to say. What was up over the old one goes with it.
  public func report(_ facts: PaneWindowFacts, by owner: UUID) {
    sheetMayCome {
      if windows[owner]?.facts == nil {
        if shownWindow != nil { closeAll() }
        shownWindow = owner
      }
      windows[owner, default: Window()].facts = facts
    }
  }

  /// The window asks for `sheet` in this call. The facts that say so come with its next update, and
  /// keys can come before. Each request has the whole limit.
  public func asks(for sheet: WritableKeyPath<PaneWindowFacts, Bool>) {
    guard let shownWindow, var facts = window.facts else { return }
    facts[keyPath: sheet] = true
    sheetMayCome {
      endSheetLimit()
      windows[shownWindow]?.facts = facts
    }
  }

  /// Runs `change`, after which the window may wait for a sheet, or wait no more. The wait has a
  /// limit: the system may never attach the sheet, and until it does no key of the window acts.
  private func sheetMayCome(after change: () -> Void) {
    let asked = asksForSheet
    change()
    let waits = window.facts?.asksForSheet == true && !window.sheet
    if !waits {
      endSheetLimit()
    } else if sheetLimit == nil {
      sheetLimit = whenLate { [weak self] in self?.sheetIsLate() }
    }
    if asksForSheet != asked { keyboard?.sheetAsked() }
  }

  private func endSheetLimit() {
    sheetLimit?.cancel()
    sheetLimit = nil
    if sheetNeverCame { sheetNeverCame = false }
  }

  private func sheetIsLate() {
    let asked = window.facts?.askedSheets ?? ""
    clientLogger.error("mac.sheet_never_came asked=\(asked, privacy: .public)")
    sheetNeverCame = true
    keyboard?.sheetAsked()
  }

  private func closeAll() { for overlay in WindowOverlay.allCases { close(overlay) } }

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
    sheetMayCome { windows[owner, default: Window()].sheet = attached }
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
  /// and there is nothing for a pane command to act on. The covers stay: each view takes its own
  /// back as it goes, and one that lives on does not report again.
  public func windowClosed(by owner: UUID) {
    workingSince[owner] = nil
    sheetMayCome {
      windows[owner] = nil
      if shownWindow == owner {
        closeAll()
        shownWindow = nil
      }
    }
  }
}
