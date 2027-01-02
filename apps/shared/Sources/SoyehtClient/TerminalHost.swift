import Foundation
import SoyehtProtocol
import SwiftTerm

@MainActor
public final class TerminalHost: NSObject, @preconcurrency TerminalViewDelegate {
  let client: EngineClient
  private let paneId: String?
  private var acceptsInput: Bool
  private let sendInput: (Data) -> Void
  private let resizeTerminal: (String?, Int, Int) -> Void
  private let ringBell: () -> Void
  private let writeClipboard: (String, TerminalView) -> Void
  private let replayOverride: (() -> Bool)?
  private var openFile: (String, FilePathReference) -> Void
  private var openWeb: (String, URL) -> Void
  private var feeding = false
  /// The replays of a view that has no rule of its own for them, as the Mac's surface has.
  private var history: TerminalHistoryDrawing?
  private var selection: String?
  private var applyingRemoteSize = false
  private var sizeMode: TerminalSizeMode
  /// The pane this screen sizes by claim (contract 28, section 6) instead of `pane.resize`.
  private var claimedPane: String?
  /// The size this screen has room for, whatever size the pane is drawn at now.
  private var naturalGrid: TerminalGrid?
  private(set) var requestedSize: (grid: TerminalGrid, at: ContinuousClock.Instant)?
  /// How long a size asked of the engine is waited for before the pane's size is trusted again.
  private static let requestGrace = Duration.seconds(2)

  init(
    client: EngineClient, paneId: String? = nil, acceptsInput: Bool,
    ringBell: @escaping () -> Void = {},
    openFile: @escaping (String, FilePathReference) -> Void = { _, _ in },
    openWeb: @escaping (String, URL) -> Void = { _, _ in },
    sizeMode: TerminalSizeMode = .fitThisScreen,
    writeClipboard: @escaping (String, TerminalView) -> Void = { _, _ in },
    isReplaying: (() -> Bool)? = nil,
    sendInput: ((Data) -> Void)? = nil,
    resizeTerminal: ((String?, Int, Int) -> Void)? = nil
  ) {
    self.client = client
    self.paneId = paneId
    self.acceptsInput = acceptsInput
    self.sendInput =
      sendInput ?? { data in
        if let paneId { client.input(data, paneId: paneId) } else { client.input(data) }
      }
    self.resizeTerminal =
      resizeTerminal ?? { paneId, cols, rows in
        if let paneId {
          client.resize(paneId: paneId, cols: cols, rows: rows)
        } else {
          client.resize(cols: cols, rows: rows)
        }
      }
    self.sizeMode = sizeMode
    self.writeClipboard = writeClipboard
    self.replayOverride = isReplaying
    self.ringBell = ringBell
    self.openFile = openFile
    self.openWeb = openWeb
  }

  func updateOpenFile(_ action: @escaping (String, FilePathReference) -> Void) {
    openFile = action
  }

  func updateOpenWeb(_ action: @escaping (String, URL) -> Void) { openWeb = action }

  func updateAcceptsInput(_ acceptsInput: Bool) { self.acceptsInput = acceptsInput }

  /// Returns whether the mode changed, so the caller can have the view measure itself again.
  @discardableResult
  func updateSizeMode(_ mode: TerminalSizeMode) -> Bool {
    guard mode != sizeMode else { return false }
    sizeMode = mode
    selection = nil
    requestedSize = nil
    return true
  }

  /// A paired device's terminal sizes `paneId` to itself while it shows it, or (`nil`) does not.
  func updateSizeClaim(_ paneId: String?) {
    guard paneId != claimedPane else { return }
    claimedPane = paneId
    selection = nil
    requestedSize = nil
  }

  func attach(_ view: TerminalView, refresh: Bool = true) {
    view.terminalDelegate = self
    guard let paneId else {
      let output = output(to: view)
      client.claimTerminalOutput(owner: self, sizes: output.sizes, sink: output.sink)
      if refresh { client.refreshTerminal() }
      return
    }
    #if os(macOS)
      // The Mac's surface claims its pane itself, with a history of its own.
      if refresh { client.refreshTerminal(paneId) }
    #else
      // A board draws several terminals, each taking its own pane's output, and asks for the
      // pane's screen itself.
      let output = output(to: view)
      client.claimTerminalOutput(
        paneId: paneId, owner: self, sizes: output.sizes, sink: output.sink)
      client.attachBoardTerminal(paneId: paneId, owner: self)
    #endif
  }

  /// What feeds `view` the output of its pane.
  private func output(
    to view: TerminalView
  ) -> (sizes: TerminalOutputSinks.Sizes, sink: (Data, Bool) -> Void) {
    let history = TerminalHistoryDrawing(view)
    history.isShown = view.window != nil
    self.history = history
    return (
      sizes: { history.written($0) },
      sink: { [weak self, weak view] bytes, reset in
        guard let self, let view else { return }
        feeding = true
        defer { feeding = false }
        if reset { view.getTerminal().resetToInitialState() }
        if !history.keeps(bytes, reset: reset) { view.feed(byteArray: Array(bytes)[...]) }
      }
    )
  }

  /// The view came on screen or left it. On a phone and a tablet that is having a window: the
  /// board makes a card for the open tab only, and a screen that is left loses its views' window.
  func shown(_ isShown: Bool) { history?.isShown = isShown }

  /// Replays the screen after the view changed its grid, so the lines are laid out again from
  /// the pane's own bytes instead of reflowed in place.
  func redraw() { client.redrawTerminal(paneId) }

  func update(_ view: TerminalView) {
    guard client.connected, let pane = representedPane else { return }
    update(view, pane: pane, connectionRevision: client.connectionRevision)
  }

  func update(_ view: TerminalView, pane: Pane, connectionRevision: UInt64) {
    let terminal = view.getTerminal()
    let revision = "\(pane.paneId):\(connectionRevision)"
    let heldElsewhere = isHeldElsewhere(pane)
    let hasRealSize = view.bounds.width > 0 && view.bounds.height > 0
    let terminalGrid = TerminalGrid(cols: terminal.cols, rows: terminal.rows)
    if naturalGrid == nil, hasRealSize, terminalGrid.isUsable { naturalGrid = terminalGrid }
    let announced = selection == revision
    let local = !heldElsewhere && !announced ? (naturalGrid ?? terminalGrid) : terminalGrid
    let action = TerminalSizePolicy.reconcile(
      mode: sizeMode, pane: grid(of: pane), local: local,
      announced: announced, requestInFlight: requestInFlight(for: pane),
      heldElsewhere: heldElsewhere, hasRealSize: hasRealSize)
    // A claim another device's hold kept from being made is made when that hold ends.
    let defersClaim = heldElsewhere && sizeMode == .fitThisScreen && claimedPane != nil
    if !defersClaim, hasRealSize || sizeMode == .followMac || heldElsewhere {
      selection = revision
    }
    #if os(macOS)
      // Output that arrived for the old grid is read on it.
      if case .adopt = action { (view as? TerminalSurface)?.flushOutput() }
    #endif
    perform(action, on: terminal)
  }

  private func isHeldElsewhere(_ pane: Pane?) -> Bool {
    client.paneSizeHeldElsewhere(pane)
  }

  private func grid(of pane: Pane) -> TerminalGrid {
    TerminalGrid(cols: Int(pane.cols), rows: Int(pane.rows))
  }

  private func perform(_ action: TerminalSizeAction, on terminal: Terminal) {
    switch action {
    case .none:
      break
    case .request(let grid):
      requestedSize = (grid, .now)
      sendResize(grid)
    case .adopt(let grid):
      adopt(grid, on: terminal)
    case .requestAndAdopt(let request, let pane):
      requestedSize = nil
      sendResize(request)
      if terminal.cols != pane.cols || terminal.rows != pane.rows { adopt(pane, on: terminal) }
    }
  }

  private func sendResize(_ grid: TerminalGrid) {
    if let claimedPane {
      client.paneSizes.report(claimedPane, grid: grid)
    } else {
      resizeTerminal(paneId, grid.cols, grid.rows)
    }
  }

  private func adopt(_ grid: TerminalGrid, on terminal: Terminal) {
    applyingRemoteSize = true
    terminal.resize(cols: grid.cols, rows: grid.rows)
    applyingRemoteSize = false
  }

  private func requestInFlight(for pane: Pane) -> Bool {
    guard let requestedSize else { return false }
    return grid(of: pane) != requestedSize.grid
      && requestedSize.at.duration(to: .now) < Self.requestGrace
  }

  func detach(_ view: TerminalView) {
    if view.terminalDelegate === self { view.terminalDelegate = nil }
    if paneId == nil {
      client.releaseTerminalOutput(owner: self)
    } else {
      #if !os(macOS)
        if let paneId { client.detachBoardTerminal(paneId: paneId, owner: self) }
      #endif
    }
  }

  public func sizeChanged(source: TerminalView, newCols: Int, newRows: Int) {
    // A size the view takes while it draws a history is that of the history, and no pane has it. A
    // program that sets its own terminal to 80 or 132 columns is asked of the engine as before.
    guard !applyingRemoteSize, drawnHistory(of: source)?.isDrawing != true else { return }
    let natural = TerminalGrid(cols: newCols, rows: newRows)
    if natural.isUsable { naturalGrid = natural }
    let pane = representedPane
    let action = TerminalSizePolicy.layoutChanged(
      mode: sizeMode, pane: pane.map(grid(of:)),
      natural: natural,
      heldElsewhere: isHeldElsewhere(pane))
    if case .request = action, client.connected, let pane {
      selection = "\(pane.paneId):\(client.connectionRevision)"
    }
    perform(action, on: source.getTerminal())
  }

  public func send(source: TerminalView, data: ArraySlice<UInt8>) {
    // Replayed control sequences must not become new input to the shell.
    #if os(macOS)
      let surface = source as? TerminalSurface
      // A new selection is known to the surface at once, and here only when the pane is drawn.
      let acceptsInput = surface?.takesKeys ?? self.acceptsInput
    #endif
    guard acceptsInput && !isReceiving(source) else { return }
    #if os(macOS)
      surface?.noteUserInput()
    #endif
    if let claimedPane { client.paneSizes.used(claimedPane) }
    sendInput(Data(data))
  }

  /// Whether the view is being fed output now: what it says then is no act of the person.
  private func isReceiving(_ view: TerminalView) -> Bool {
    #if os(macOS)
      return feeding || (view as? TerminalSurface)?.isReceivingOutput == true
        || drawnHistory(of: view)?.isDrawing == true
    #else
      return feeding || drawnHistory(of: view)?.isDrawing == true
    #endif
  }

  private func drawnHistory(of view: TerminalView) -> TerminalHistoryDrawing? {
    #if os(macOS)
      return (view as? TerminalSurface)?.history ?? history
    #else
      return history
    #endif
  }

  public func setTerminalTitle(source: TerminalView, title: String) {}
  public func hostCurrentDirectoryUpdate(source: TerminalView, directory: String?) {}
  public func scrolled(source: TerminalView, position: Double) {}
  public func requestOpenLink(source: TerminalView, link: String, params: [String: String]) {
    guard let workspaceId = representedPane?.workspaceId else { return }
    if let dialect = client.filePathDialect,
      let reference = FilePathReference.parse(link, dialect: dialect)
    {
      openFile(workspaceId, reference)
    } else if let destination = WebLinkRouting.destination(
      for: link, openExternalLinksInSoyeht: true)
    {
      switch destination {
      case .soyeht(let url), .system(let url): openWeb(workspaceId, url)
      }
    }
  }
  public func bell(source: TerminalView) {
    guard !isReplaying(source) else { return }
    ringBell()
  }
  public func clipboardCopy(source: TerminalView, content: Data) {
    // A replay plays recorded output again, and its copy requests were answered when they
    // first happened: only what the program writes now may reach the clipboard.
    guard !isReplaying(source), let text = TerminalClipboardPolicy.copiedText(content) else {
      return
    }
    writeClipboard(text, source)
  }
  /// A program in the terminal never reads the clipboard; the person pastes on purpose.
  public func clipboardRead(source: TerminalView) -> Data? { nil }
  public func iTermContent(source: TerminalView, content: ArraySlice<UInt8>) {}
  public func rangeChanged(source: TerminalView, startY: Int, endY: Int) {}

  /// Whether `view` is being fed recorded output (a replay in flight or a history drawn from one).
  private func isReplaying(_ view: TerminalView) -> Bool {
    isReplaying || drawnHistory(of: view)?.isDrawingReplay == true
  }

  private var isReplaying: Bool {
    if let replayOverride { return replayOverride() }
    return representedPane.map { client.terminalStreams.isReplaying($0.paneId) } ?? false
  }

  private var representedPane: Pane? {
    if let paneId { return client.pane(paneId) }
    return client.selectedPane
  }
}
