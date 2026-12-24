import Foundation
import SoyehtProtocol

/// Numbers the pages in the order the client takes them, over every connection of the app, so
/// that a view can tell a page read after its last edit from one read before.
@MainActor public enum EditorPageOrder {
  private static var taken: UInt64 = 0

  public static func next() -> UInt64 {
    taken &+= 1
    return taken
  }
}

/// Where the person's caret is while the text on screen cannot say.
///
/// A text view holds a part of the file (`EditorDisplayWindow`), so a page that replaces it may
/// not hold the caret's line: the person scrolled far away, or an edit pushed the line past the
/// end of the page. The text view then has its caret at the start of its text, which is nobody's
/// choice. This holds the real one, in lines of the file, until a page brings it back or the
/// person puts the caret somewhere. A key pressed meanwhile waits: it is done at the caret, once
/// the page that holds it is on screen, and never at the place the text view fell back to.
@MainActor public final class EditorCaretKeeper {
  /// A key done on the selections the text view has when it is done.
  public typealias Key = @MainActor () -> Void

  /// The most keys that wait for a page: one that never comes does not grow this without end.
  static let keyLimit = 1_000

  /// The caret's place in the file while the text on screen does not hold it.
  public private(set) var away: TextPosition?
  private var waiting: [Key] = []
  private var calling = false
  private var releasing = false
  private var fileId: String?
  /// The newest page the client held when the text on screen was last edited.
  private var editedOver: UInt64?

  public init() {}

  /// Starts anew for another file.
  public func follow(_ fileId: String) {
    guard self.fileId != fileId else { return }
    self.fileId = fileId
    away = nil
    waiting = []
    editedOver = nil
  }

  // MARK: The page and the edits

  /// The text on screen was edited while `page` (`EditorFileView.pageRead`) was the newest.
  public func edited(over page: UInt64) { editedOver = page }

  /// Whether the text on screen has edits that `page` was read without. Such a page neither
  /// replaces the text nor says where a line of it starts; the reload an edit is owed does.
  public func isNewer(than page: UInt64) -> Bool { editedOver.map { page <= $0 } ?? false }

  /// A page read after the edits is on screen. True when there were any: the page is then drawn
  /// even at the revision already drawn, because an edit the engine refused is still in the text.
  public func tookPage() -> Bool {
    defer { editedOver = nil }
    return editedOver != nil
  }

  // MARK: The caret

  /// The selections of the text view once `viewport` replaced `text`, which began at line
  /// `start` and had `previous`: each where its lines now are. When the viewport does not hold
  /// them the caret is `away`, and the text view gets the start of its text, where nothing is
  /// typed. `published` is the caret last shown for this file, for a view that is new.
  public func selections(
    in viewport: FileReadResult, previous: [NSRange], text: String, from start: UInt32,
    published: TextPosition?
  ) -> [NSRange] {
    if away == nil {
      if !text.isEmpty || start == viewport.fromLine,
        let carried = EditorDisplayWindow.carried(previous, text: text, from: start, into: viewport)
      {
        return carried
      }
      let caret = EditorEditing.textPosition(
        text: text, viewportStartLine: start, utf16Offset: previous.first?.location ?? 0)
      away = (text.isEmpty ? published : nil) ?? caret ?? TextPosition(line: start, column: 0)
    }
    // The file got shorter than that: its end is the caret's place.
    if let caret = away, viewport.file.lineCount > 0, caret.line >= viewport.file.lineCount {
      away = TextPosition(line: viewport.file.lineCount - 1, column: .max)
    }
    guard let caret = away, let offset = EditorViewportPaging.localOffset(caret, in: viewport)
    else { return [NSRange(location: 0, length: 0)] }
    away = nil
    releaseSoon()
    return [NSRange(location: offset, length: 0)]
  }

  /// The person, or a jump, put the caret on `line` of the text on screen. Keys that waited to
  /// be done elsewhere are dropped: this is not the place they were typed for.
  public func placed(on line: @autoclosure () -> UInt32?) {
    guard let caret = away else { return }
    away = nil
    if caret.line == line() { releaseSoon() } else { waiting = [] }
  }

  /// Takes a key whose place is the caret when the text on screen does not hold the caret, or
  /// when keys pressed before it still wait. `bring` asks for the page that holds the caret; when
  /// it says it could not, the keys are dropped. False: the key is to be done now.
  public func holds(
    _ key: @escaping Key, bring: @escaping @MainActor (TextPosition) async -> Bool
  ) -> Bool {
    guard away != nil || (!waiting.isEmpty && !releasing) else { return false }
    if waiting.count < Self.keyLimit { waiting.append(key) }
    guard let caret = away, !calling else { return true }
    calling = true
    Task {
      if await !bring(caret) { waiting = [] }
      calling = false
    }
    return true
  }

  /// After the render that brought the caret, which must end before its text is edited.
  private func releaseSoon() {
    guard !waiting.isEmpty else { return }
    Task { release() }
  }

  private func release() {
    releasing = true
    defer { releasing = false }
    while away == nil, !waiting.isEmpty { waiting.removeFirst()() }
  }

  /// Whether a command of the text view starts from the caret. Scrolling, the ends of the file
  /// and selecting everything do not.
  public nonisolated static func startsFromCaret(_ command: String) -> Bool {
    let free = [
      "cancelOperation:", "moveToBeginningOfDocument:", "moveToEndOfDocument:", "noop:",
      "selectAll:",
    ]
    return !command.hasPrefix("scroll") && !free.contains(command)
  }
}
