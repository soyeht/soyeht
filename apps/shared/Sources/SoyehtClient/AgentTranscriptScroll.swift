import Foundation
import SoyehtProtocol

/// Where an agent transcript was left. A pane's view is unmounted when its workspace is not
/// shown, so the place lives with the pane's replica: coming back restores it, at the
/// bottom for a person who was following the agent or at the same row for one who had
/// scrolled up. A pane never seen starts at the bottom, as after a relaunch.
///
/// A reference, read and written by the transcript view on the main actor only.
public final class AgentTranscriptScroll: @unchecked Sendable {
  public enum Place: Equatable, Sendable {
    case bottom
    case row(String)
  }

  /// How many jumps a restoration may take, a moment apart.
  static let restorePasses = 3
  static let restorePassMs = 100

  public private(set) var place: Place = .bottom
  /// Whether the conversation is on screen, which sets how much of it the replica holds
  /// (`AgentTranscriptWindow`); the store keeps it from the views that show the pane
  /// (`AgentPaneStore.setViewer`) and sets it on each view it makes.
  var isShown = false
  /// True from the moment a view is mounted until its restoration ends, and again once the view
  /// is gone: the next one starts restoring before its first report, which would otherwise be
  /// recorded as the person's and lose the place. What the viewport reports meanwhile is the
  /// restoration's own doing, not the person's, and is not recorded.
  var isRestoring = true

  public init() {}

  /// Records the row at the viewport's bottom edge, or the bottom marker when the newest
  /// message is in view. `nil` means the scroll view has not reported yet.
  public func record(bottomVisibleId: String?) {
    guard let bottomVisibleId else { return }
    place =
      bottomVisibleId == AgentConversationFollow.bottomAnchor
      ? .bottom : .row(bottomVisibleId)
  }

  /// How many lines a page of an assistive technology's scroll passes, at least.
  static let pageLines = 10

  /// Where a scroll by a page goes from `bottomId`, the row at the viewport's bottom edge (the
  /// newest one when no row is reported there). A page is whole rows: at least one.
  static func page(_ rows: [AgentTranscriptEntry], from bottomId: String?, up: Bool) -> Place {
    guard !rows.isEmpty else { return .bottom }
    var index = rows.firstIndex { $0.id == bottomId } ?? rows.count - 1
    var passed = 0
    while passed < pageLines && (up ? index > 0 : index < rows.count - 1) {
      if up {
        passed += lines(rows[index])
        index -= 1
      } else {
        index += 1
        passed += lines(rows[index])
      }
    }
    return !up && index == rows.count - 1 ? .bottom : .row(rows[index].id)
  }

  /// The characters a line of a row holds in a wide pane: a narrower pane draws more lines than
  /// are counted here, so a page is at most as long as it says.
  private static let charactersPerLine = 100

  /// The least lines a row draws: a thought is folded, a tool call is one line.
  static func lines(_ entry: AgentTranscriptEntry) -> Int {
    guard case .message(let message) = entry else { return 1 }
    return lines(message)
  }

  static func lines(_ message: TranscriptMessage) -> Int {
    switch message.kind {
    case .message:
      let breaks = message.text.utf8.count { $0 == UInt8(ascii: "\n") } + 1
      return max(breaks, message.text.utf8.count / charactersPerLine + 1)
    default: return 1
    }
  }

  /// Where to scroll when the pane returns. A row that is no longer in the transcript
  /// (older messages not loaded) falls back to the bottom.
  public func restoration(rowIds: [String]) -> Place {
    if case .row(let id) = place, !rowIds.contains(id) { return .bottom }
    return place
  }

  /// Where a view that is made now opens over these rows: where its restoration will go. With no
  /// row to judge by yet, the saved place says.
  func opening(rowIds: [String]) -> Place {
    rowIds.isEmpty ? place : restoration(rowIds: rowIds)
  }

  /// A restoration that goes to the end because the row is gone leaves the pane there: nothing
  /// reports it afterwards, and a row kept here would be gone back to once its message is loaded
  /// again, from a pane that has followed the agent since.
  func forgetRowThatIsGone(rowIds: [String]) {
    place = opening(rowIds: rowIds)
  }
}
