import Foundation
import SoyehtProtocol

/// Numbers the pages in the order the client takes them, over every connection of the app, so
/// that a view can tell a page read after its last edit from one read before.
@MainActor enum EditorPageOrder {
  private static var taken: UInt64 = 0

  static func next() -> UInt64 {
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
/// the page that holds it is on screen, and never at the place the text view fell back to. Where
/// no page can be asked for, the key is not taken, and the pane says so for as long as that lasts
/// (`EngineClient.editorConnectionNotice(_:caret:)`).
@MainActor public final class EditorCaretKeeper {
  /// A key done on the selections the text view has when it is done.
  public typealias Key = @MainActor () -> Void

  /// What the text view does with the page the client holds.
  public enum Drawing: Sendable {
    /// The page was read before the last key: the text stays, and the reload that key is owed
    /// brings the next page.
    case keepsText
    /// Such a page, whose text is the one that was typed in: what surrounds the text follows it.
    case follows
    case draws
  }

  /// The most keys that wait for a page: one that never comes does not grow this without end.
  static let keyLimit = 1_000

  /// The caret's place in the file while the text on screen does not hold it.
  public private(set) var away: TextPosition?
  private var waiting: [Key] = []
  /// Where the keys that wait are to be done, once the caret is back there (`releaseSoon`).
  private var ready: TextPosition?
  /// The request for the caret's page that is on its way, and the number the next one gets.
  private var asking: UInt64?
  private var asked: UInt64 = 0
  /// The person was told that keys were not typed; once is enough until the caret is back.
  private var told = false
  private weak var client: EngineClient?
  private var fileId = ""
  /// The newest page the client held when the text on screen was last edited.
  private var editedOver: UInt64?
  private var moves = EditorLineMoves()

  public init() {}

  /// Starts anew for another file.
  public func follow(_ fileId: String, in client: EngineClient) {
    self.client = client
    guard self.fileId != fileId else { return }
    if !waiting.isEmpty { dropWaiting() }
    self.fileId = fileId
    (away, waiting, asking, told, editedOver) = (nil, [], nil, false, nil)
    // The text on screen is another file's: nothing in it moved.
    _ = moves.take(client.editorFiles[fileId]?.lineMove)
  }

  // MARK: The page and the edits

  /// The text on screen is about to be edited over the page the client holds now.
  public func edited() { editedOver = client?.editorFiles[fileId]?.pageRead }

  /// Whether `page` (`EditorFileView.pageRead`) is drawn. `isOnScreen` says that the text on
  /// screen was rendered from it. A page with every edit in it, read or typed in without a
  /// connection, is newer than the last edit and is drawn.
  public func drawing(of page: UInt64, isOnScreen: Bool) -> Drawing {
    guard let edited = editedOver, page <= edited else {
      editedOver = nil
      return .draws
    }
    return isOnScreen ? .follows : .keepsText
  }

  // MARK: The caret

  /// The selections of the text view once `viewport` replaced `text`, which began at line
  /// `start` and had `previous`: each where its lines now are. When the viewport does not hold
  /// them the caret is `away`, and the text view gets the start of its text, where nothing is
  /// typed. A view that is new, whose `text` is empty, has them where the last one of the file had
  /// them (`EditorPlaces`). A caret on lines that `lineMove` moved goes with them, on screen or
  /// not.
  public func selections(
    in viewport: FileReadResult, previous: [NSRange], text: String, from start: UInt32,
    lineMove: EditorLineMove? = nil
  ) -> [NSRange] {
    let made = moves.take(lineMove)
    // A view that is new has no text whose lines moved.
    let move = text.isEmpty ? nil : made
    away = away.map { move?.moved($0) ?? $0 }
    ready = ready.map { move?.moved($0) ?? $0 }
    if away == nil, text.isEmpty, let kept = client?.editorPlaces[viewport.file] {
      if let ranges = kept.ranges(in: viewport) { return ranges }
      away = kept.selections.first?.start
    }
    if away == nil {
      if !text.isEmpty || start == viewport.fromLine,
        let carried = EditorDisplayWindow.carried(
          previous, text: text, from: start, into: viewport, moved: move)
      {
        return carried
      }
      let caret = EditorEditing.textPosition(
        text: text, viewportStartLine: start, utf16Offset: previous.first?.location ?? 0
      ).map { move?.moved($0) ?? $0 }
      away = caret ?? TextPosition(line: start, column: 0)
    }
    // The file got shorter than that: its end is the caret's place.
    if let caret = away, viewport.file.lineCount > 0, caret.line >= viewport.file.lineCount {
      away = TextPosition(line: viewport.file.lineCount - 1, column: .max)
    }
    guard let caret = away, let offset = EditorViewportPaging.localOffset(caret, in: viewport)
    else {
      // The page that was asked for came and was replaced before it was drawn.
      if asking == nil, !waiting.isEmpty, client?.editorPage(fileId, holds: away) != true {
        dropWaiting()
      }
      return [NSRange(location: 0, length: 0)]
    }
    (away, told) = (nil, false)
    releaseSoon(at: caret)
    return [NSRange(location: offset, length: 0)]
  }

  /// The person put the caret on `line` of the text on screen.
  public func placed(on line: @autoclosure () -> UInt32?) {
    // The page on its way would bring the caret back to where it was.
    if leave(for: line()) { client?.forgetCaretTarget(fileId) }
  }

  /// A jump put the caret on `line`, while the view was drawn. Its target took the place of the
  /// one that would bring the caret back.
  public func landed(on line: @autoclosure () -> UInt32?) { _ = leave(for: line()) }

  /// The caret is on `line` now. Keys that waited to be done elsewhere are dropped: this is not
  /// the place they were typed for. Returns whether the page of where it was is on its way.
  private func leave(for line: @autoclosure () -> UInt32?) -> Bool {
    guard let caret = away else {
      // Back at its place and moved on before the keys were done, as by a jump on the same page.
      if !waiting.isEmpty, let ready, ready.line != line() {
        dropWaiting()
        told = false
      }
      return false
    }
    let isThere = caret.line == line()
    if !isThere, !waiting.isEmpty { dropWaiting() }
    (away, told) = (nil, false)
    if isThere {
      releaseSoon(at: caret)
      return false
    }
    defer { asking = nil }
    return asking != nil
  }

  /// Takes a key whose place is the caret when the text on screen does not hold the caret, or
  /// when keys pressed before it still wait. False: the key is to be done now.
  public func holds(_ key: @escaping Key) -> Bool {
    guard away != nil || !waiting.isEmpty else { return false }
    if away != nil, !readsPages {
      // The pane says that this key has no place, not what became of the command before it.
      client?.noteEditorCommand(fileId, nil)
      return true
    }
    // No page has room for edits that are held here, and the person was told: asked for every
    // key, it would send them again each time.
    if told, client?.holdsEditorEdits(fileId) == true { return true }
    if waiting.count < Self.keyLimit { waiting.append(key) } else { tell() }
    if away != nil, asking == nil { askForPage() }
    return true
  }

  /// Whether a command that moves the caret moves it on the page the pane has, from where the
  /// text view shows it, because the pane asks for no other page. The caret is then there.
  public func movesOnPage(_ command: String) -> Bool {
    guard away != nil, !readsPages, command.hasPrefix("move") || command.hasPrefix("page") else {
      return false
    }
    placed(on: nil)
    return true
  }

  private var readsPages: Bool { client?.readsEditorPages(fileId) == true }

  /// Where the caret is in the text the client holds, whose lines the view may not have moved yet.
  private var place: TextPosition? {
    let move = moves.pending(client?.editorFiles[fileId]?.lineMove)
    return away.map { move?.moved($0) ?? $0 }
  }

  private func askForPage() {
    asked &+= 1
    let request = asked
    asking = request
    Task {
      // The caret was put elsewhere before this began: a jump would take it back from there.
      guard asking == request else { return }
      // An edit on its way can be put on another writer's text, where the caret has another line.
      await client?.settleEditorWrites(fileId)
      guard asking == request else { return }
      // Its page can have come meanwhile.
      guard let caret = place else {
        asking = nil
        return
      }
      await client?.bringEditorCaret(fileId, to: caret)
      guard asking == request else { return }
      asking = nil
      // Asked of where the caret now is: its line can have moved while the page was read.
      if let place, client?.editorPage(fileId, holds: place) != true { dropWaiting() }
    }
  }

  private func dropWaiting() {
    waiting = []
    tell()
  }

  /// Decided here and said after the render that may have found the keys without a page: the
  /// caret can be back by then. The keys were typed while connected, so it is said also when the
  /// connection ended since; it then does not count for the keys of the next connection.
  private func tell() {
    guard !told, let client else { return }
    told = client.connected
    Task { client.tell(ClientFailure.editorCommand(ClientPolicy.editorKeysNotTyped)) }
  }

  /// After the render that brought the caret, which must end before its text is edited. The view
  /// reports each move of the caret meanwhile (`placed`, `landed`), and one off `caret` drops the
  /// keys.
  private func releaseSoon(at caret: TextPosition) {
    guard !waiting.isEmpty else { return }
    ready = caret
    Task { release() }
  }

  private func release() {
    guard away == nil else { return }
    let keys = waiting
    waiting = []
    for key in keys { key() }
  }

  /// The commands of the text view that do not start from the caret; those that scroll do not
  /// either.
  private nonisolated static let free: Set<String> = [
    "cancelOperation:", "moveToBeginningOfDocument:", "moveToEndOfDocument:", "noop:", "selectAll:",
  ]

  public nonisolated static func startsFromCaret(_ command: String) -> Bool {
    !command.hasPrefix("scroll") && !free.contains(command)
  }
}
