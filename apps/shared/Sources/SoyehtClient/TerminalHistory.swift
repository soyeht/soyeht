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
/// and is drawn in one step when its view is on screen: no frame shows a size the view does not
/// have, and a pane nobody looks at costs nothing.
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
  /// replay is over.
  mutating func written(at grid: TerminalGrid?, view: TerminalGrid) {
    guard !held.isEmpty || (grid ?? view) != view else { return }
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
  @MainActor static func draw(
    _ stretches: [Stretch], on terminal: Terminal, feed: (Data) -> Void
  ) {
    guard !stretches.isEmpty else { return }
    let (cols, rows) = (terminal.cols, terminal.rows)
    for stretch in stretches {
      terminal.resize(cols: stretch.grid.cols, rows: stretch.grid.rows)
      feed(stretch.bytes)
    }
    terminal.resize(cols: cols, rows: rows)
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
