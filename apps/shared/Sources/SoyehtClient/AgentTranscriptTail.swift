/// Which rows of a transcript are laid out exactly, and which lazily.
///
/// A lazy stack only estimates the height of the rows it has not drawn, and SwiftUI's can put
/// the end of its content far from where it draws them: the transcript then stops short of its
/// last line, or shows nothing where its newest rows should be. So the newest rows are laid out
/// with their real heights, and only the rows before them are lazy: a long conversation costs
/// what its end costs. Every exact row is laid out again by each streamed chunk, so no more of
/// them are exact than it takes to hold the end of the view.
enum AgentTranscriptTail {
  /// How many lines of the rows before the newest are laid out exactly, at least.
  static let lines = 40
  /// The most rows laid out exactly, however short they are.
  static let rows = 30
  /// The characters a line of a row holds in a wide pane: fewer lines are counted than a
  /// narrower pane draws, so the exact rows only get taller there.
  static let charactersPerLine = 100

  /// The index of the first of the settled rows (all but the newest, which is always laid out
  /// exactly) laid out exactly: those before the newest until they fill the view. It does not
  /// count the newest row, so it stays put while that one streams, and moves only when a row is
  /// added: each move takes rows from one of the two lists to the other, which makes them anew.
  static func start(_ entries: [AgentTranscriptEntry]) -> Int {
    let newest = max(0, entries.count - 1)
    var start = newest
    var counted = 0
    while start > 0 && counted < lines && newest - start < rows {
      start -= 1
      counted += height(entries[start])
    }
    return start
  }

  /// The least lines a row draws: a thought is folded, a tool call is one line, a usage report
  /// is not drawn.
  static func height(_ entry: AgentTranscriptEntry) -> Int {
    guard case .message(let message) = entry else { return 1 }
    switch message.kind {
    case .usage: return 0
    case .message:
      let breaks = message.text.utf8.count { $0 == UInt8(ascii: "\n") } + 1
      return max(breaks, message.text.utf8.count / charactersPerLine + 1)
    default: return 1
    }
  }
}
