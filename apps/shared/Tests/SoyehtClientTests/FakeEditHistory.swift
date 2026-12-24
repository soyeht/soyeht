import Foundation
import SoyehtProtocol

@testable import SoyehtClient

/// The engine's history of one file as a stand-in keeps it (`soyeht-editor`'s `history.rs`): the
/// writes of one burst are one step, and the caret goes where the change replayed last was made.
struct FakeEditHistory {
  private struct Change {
    let made: TextEdit
    let takenBack: TextEdit
  }
  private var undo: [[Change]] = []
  private var redo: [[Change]] = []
  private var joins = false

  /// The next write starts a step of its own, as one that comes 300 ms after the last.
  mutating func pause() { joins = false }

  /// False for an edit that reaches past the text, which the engine refuses.
  static func fits(_ edit: TextEdit, in lines: [String]) -> Bool {
    [edit.range.start, edit.range.end].allSatisfy {
      Int($0.line) < lines.count && Int($0.column) <= lines[Int($0.line)].utf16.count
    }
  }

  /// Makes the edits of one write in `lines` and records them.
  mutating func write(_ edits: [TextEdit], to lines: inout [String]) {
    let changes = edits.reversed().map { edit in
      let range = SoyehtProtocol.TextRange(
        start: edit.range.start, end: Self.end(of: edit.text, from: edit.range.start))
      let change = Change(
        made: edit, takenBack: TextEdit(range: range, text: Self.text(of: edit.range, in: lines)))
      Self.apply(edit, to: &lines)
      return change
    }
    if joins, !undo.isEmpty { undo[undo.count - 1] += changes } else { undo.append(changes) }
    (redo, joins) = ([], true)
  }

  /// The caret's place after the step, or nil when there is none that way.
  mutating func replay(
    _ direction: EditorHistoryDirection, in lines: inout [String]
  ) -> TextPosition? {
    let undoes = direction == .undo
    guard let step = undoes ? undo.popLast() : redo.popLast() else { return nil }
    var caret = TextPosition(line: 0, column: 0)
    for edit in undoes ? step.reversed().map(\.takenBack) : step.map(\.made) {
      Self.apply(edit, to: &lines)
      caret = Self.end(of: edit.text, from: edit.range.start)
    }
    if undoes { redo.append(step) } else { undo.append(step) }
    joins = false
    return caret
  }

  private static func apply(_ edit: TextEdit, to lines: inout [String]) {
    let (start, end) = (edit.range.start, edit.range.end)
    let head = (lines[Int(start.line)] as NSString).substring(to: Int(start.column))
    let tail = (lines[Int(end.line)] as NSString).substring(from: Int(end.column))
    lines.replaceSubrange(
      Int(start.line)...Int(end.line),
      with: (head + edit.text + tail).components(separatedBy: "\n"))
  }

  private static func text(of range: SoyehtProtocol.TextRange, in lines: [String]) -> String {
    var taken = Array(lines[Int(range.start.line)...Int(range.end.line)])
    let last = taken.count - 1
    taken[last] = (taken[last] as NSString).substring(to: Int(range.end.column))
    taken[0] = (taken[0] as NSString).substring(from: Int(range.start.column))
    return taken.joined(separator: "\n")
  }

  private static func end(of text: String, from start: TextPosition) -> TextPosition {
    let lines = text.components(separatedBy: "\n")
    let last = UInt32(lines[lines.count - 1].utf16.count)
    return TextPosition(
      line: start.line + UInt32(lines.count - 1),
      column: lines.count == 1 ? start.column + last : last)
  }
}
