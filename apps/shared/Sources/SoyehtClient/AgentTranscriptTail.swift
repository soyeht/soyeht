/// Which rows of a transcript are laid out exactly, and which lazily.
///
/// A lazy stack only estimates the height of the rows it has not drawn, and SwiftUI's can put
/// the end of its content far from where it draws them: the transcript then stops short of its
/// last line, or shows nothing where its newest rows should be. So the newest rows, enough of
/// them to fill the view, are laid out with their real heights, and only the rows before them
/// are lazy: a long conversation costs what its end costs.
enum AgentTranscriptTail {
  /// How many lines of the end of a transcript are laid out exactly: more than a pane shows.
  static let lines = 80
  /// The most rows laid out exactly, however short they are.
  static let rows = 30
  /// The characters a line of a row holds in a wide pane: fewer lines are counted than a
  /// narrower pane draws, so the exact rows only get taller there.
  static let charactersPerLine = 100

  /// The index of the first row laid out exactly: the newest row, and the rows before it until
  /// they fill the view. While a reply is short the reply before it stays exact; once it fills
  /// the view by itself, the rows before it are lazy again.
  static func start(_ entries: [AgentTranscriptEntry]) -> Int {
    var start = entries.count
    var counted = 0
    while start > 0 && counted < lines && entries.count - start < rows {
      start -= 1
      counted += height(entries[start])
    }
    return start
  }

  /// The least lines a row draws: a thought is folded, a tool call is one line, a usage report
  /// is not drawn.
  private static func height(_ entry: AgentTranscriptEntry) -> Int {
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
