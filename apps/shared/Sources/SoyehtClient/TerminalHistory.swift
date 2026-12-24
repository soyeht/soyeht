import Foundation
import SoyehtProtocol
import SwiftTerm

/// Where, in the bytes of one delivery, the size they were written at changes.
struct TerminalSizeChange: Equatable {
  var at: Int
  var grid: TerminalGrid
}

/// A replay is drawn at the sizes it was written at (ADR 0224). A program writes for the size its
/// terminal has, so each stretch of the history is laid out at its own and the result is fitted to
/// the view. From the first stretch of another size on, a replay waits here until all of it is here,
/// and is drawn in one step when its view is shown (`TerminalHistoryDrawing`): no frame shows a size
/// the view does not have, and a pane nobody looks at costs nothing.
struct TerminalHistory {
  struct Stretch {
    var grid: TerminalGrid
    var bytes: Data
  }

  private var held: [Stretch] = []
  /// All of the replay is here.
  private(set) var isWhole = false

  /// The replay starts over.
  mutating func forget() { self = TerminalHistory() }

  /// Keeps `bytes` when they belong to a replay that waits, or come after it. False when they do not.
  mutating func hold(_ bytes: Data) -> Bool {
    guard !held.isEmpty else { return false }
    held[held.count - 1].bytes.append(bytes)
    return true
  }

  /// What is received next was written at `grid`, or, with nil, at the size the view has: the
  /// replay is over. A size nothing was written at is dropped, and past the sizes a replay may have
  /// the oldest output is taken to have the size of the output after it, as in the engine: each size
  /// costs a layout of all that is drawn so far.
  mutating func written(at grid: TerminalGrid?, view: TerminalGrid) {
    guard !held.isEmpty || (grid ?? view) != view else { return }
    if held.last?.bytes.isEmpty == true { held.removeLast() }
    if held.count >= ProtocolLimits.terminalSizes, grid != nil {
      held[1].bytes = held[0].bytes + held[1].bytes
      held.removeFirst()
    }
    held.append(Stretch(grid: grid ?? view, bytes: Data()))
    isWhole = grid == nil
  }

  /// The replay that waits, if all of it is here, for `draw`.
  mutating func takeWhole() -> [Stretch] {
    guard isWhole else { return [] }
    defer { forget() }
    return held
  }

  /// Draws `stretches` on `terminal`, each at its size, and gives it the size it had.
  @MainActor fileprivate static func draw(
    _ stretches: [Stretch], on terminal: Terminal, feed: (Data) -> Void
  ) {
    let (cols, rows) = (terminal.cols, terminal.rows)
    for stretch in stretches {
      terminal.resize(cols: stretch.grid.cols, rows: stretch.grid.rows)
      feed(stretch.bytes)
    }
    terminal.resize(cols: cols, rows: rows)
  }
}

/// When one terminal view draws a replay that waits: at once if it is shown, else when it is, or in
/// its turn after its program wrote. The view says only whether it is shown.
@MainActor final class TerminalHistoryDrawing {
  /// Where a view that is not shown waits for its turn; the views of one window share it.
  var turns = TerminalHistoryTurns()
  /// Whether a person sees the view.
  var isShown = false {
    didSet { if isShown { draw() } }
  }
  /// The view is being fed a replay, at sizes that are not its own.
  private(set) var isDrawing = false
  private var history = TerminalHistory()
  private var hasAskedForTurn = false
  private weak var view: TerminalView?
  private let beforeDrawing: () -> Void

  /// `beforeDrawing` feeds what the view received earlier and has not been fed.
  init(_ view: TerminalView, beforeDrawing: @escaping () -> Void = {}) {
    self.view = view
    self.beforeDrawing = beforeDrawing
  }

  /// Whether `bytes` wait here. When they do not, the view is fed them.
  func keeps(_ bytes: Data, reset: Bool) -> Bool {
    if reset { history.forget() }
    guard history.hold(bytes) else { return false }
    askForTurn()
    return true
  }

  /// What is received next was written at `grid`, or, with nil, at the size of the view.
  func written(at grid: TerminalGrid?) {
    guard let terminal = view?.getTerminal() else { return }
    history.written(at: grid, view: TerminalGrid(cols: terminal.cols, rows: terminal.rows))
    if isShown { draw() }
  }

  private func askForTurn() {
    guard history.isWhole, !hasAskedForTurn else { return }
    hasAskedForTurn = true
    turns.ask { [weak self] in
      self?.hasAskedForTurn = false
      self?.draw()
    }
  }

  /// Draws the replay that waits, if all of it is here.
  private func draw() {
    let stretches = history.takeWhole()
    guard let view, !stretches.isEmpty else { return }
    beforeDrawing()
    isDrawing = true
    defer { isDrawing = false }
    TerminalHistory.draw(stretches, on: view.getTerminal()) {
      view.feed(byteArray: Array($0)[...])
    }
  }
}

/// The turns of the hidden tabs whose programs write after a replay. Their histories are drawn then,
/// for a bell to ring when it rings, one for each display frame: with many of them after a
/// connection, the person waits for one at most.
@MainActor final class TerminalHistoryTurns {
  private let scheduleFrame: TerminalOutputCoalescer.FrameTimer
  private var waiting: [@MainActor () -> Void] = []
  private var isScheduled = false

  init(
    scheduleFrame: @escaping TerminalOutputCoalescer.FrameTimer = TerminalOutputCoalescer
      .sleepOneFrame
  ) {
    self.scheduleFrame = scheduleFrame
  }

  func ask(_ draw: @escaping @MainActor () -> Void) {
    waiting.append(draw)
    scheduleNext()
  }

  private func scheduleNext() {
    guard !isScheduled, !waiting.isEmpty else { return }
    isScheduled = true
    scheduleFrame(ClientPolicy.terminalOutputFlushMs) { [weak self] in
      guard let self else { return }
      isScheduled = false
      waiting.removeFirst()()
      scheduleNext()
    }
  }
}
