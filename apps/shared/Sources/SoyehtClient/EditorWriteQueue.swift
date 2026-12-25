import Foundation
import SoyehtProtocol

/// What was typed in one file since the page the replica holds was read: the edits the engine
/// took, which that page may not show yet, and those it has not acknowledged. An edit leaves the
/// queue only when a page that has it was read, or when the person discards it: a connection that
/// ends keeps the queue, and the next one sends the rest with the same revision and key.
struct EditorWriteQueue {
  /// The edits of one keystroke, which the engine takes whole.
  struct Batch {
    let key = UUID().uuidString
    var edits: [TextEdit]
    /// Sent at least once: what was sent is repeated as it was, or the engine refuses the key.
    var attempted = false
    /// The revision the engine gave the file with this batch in it.
    var revision: String?

    /// What the edits take here. One that only deletes has no text, and is kept all the same.
    static func bytes(_ edits: [TextEdit]) -> Int {
      edits.reduce(0) { $0 + $1.text.utf8.count + MemoryLayout<TextEdit>.stride }
    }
  }

  /// Why the queue waits instead of sending.
  enum Halt: Equatable {
    /// No answer that can be used: the connection ended, or it is up and none came, or it cannot
    /// be read. The next connection, the next try or the next keystroke sends the rest.
    case unanswered
    /// The disk changed under the draft and the person has not chosen: a write would choose.
    case conflict
    /// The engine will not take them. The person discards them, after copying what they need.
    case refused
  }

  private(set) var batches: [Batch] = []
  /// How many of `batches`, from the first, the engine acknowledged.
  private(set) var acknowledged = 0
  /// How many of `batches`, from the first, the replica's page already shows.
  var shown = 0
  /// The revision the first unacknowledged batch was typed on.
  private(set) var base: String
  /// The disk revision the person had on screen at the last keystroke.
  private(set) var seenDiskRevision: String
  var halt: Halt?
  /// The person's choice over a conflict is being taken: nothing more goes out until it answers.
  var heldForChoice = false
  var sends: Bool { halt == nil && !heldForChoice }
  /// The engine's reason, while the last send of these edits ended in a refusal.
  var refusalReason: String?
  /// The person was asked, and closes the pane without these edits.
  var closeConfirmed = false
  /// A close sent these edits, got no answer on a connection that was up, and left the pane.
  var closeStopped = false
  /// A failure of these edits that nothing else shows was told: the next keystroke does not tell
  /// it again.
  var failureTold = false
  /// A try that nobody asked for is on its way (`takeRetry`).
  var retryWaits = false
  /// The page the replica had, or read since, without any of `batches`: the text they were typed
  /// on.
  var page: FileReadResult?
  /// Some of the unacknowledged edits waited for a connection. The person did not see the file
  /// change under them, so they are never put on another text.
  var waitedForConnection = false
  /// How many times in a row the unacknowledged edits were put on a newer text.
  private var placings = 0
  private var backoff = ReconnectBackoff()
  /// What the unacknowledged batches take, counted as they come and go: a keystroke does not
  /// count them again.
  private(set) var unsentBytes = 0

  init(base: String, seenDiskRevision: String, page: FileReadResult? = nil) {
    self.page = page
    self.base = base
    self.seenDiskRevision = seenDiskRevision
  }

  var next: Batch? { acknowledged < batches.count ? batches[acknowledged] : nil }
  var hasUnacknowledged: Bool { acknowledged < batches.count }
  /// Whether no more may wait: the pane stops taking keystrokes, and what it has stays.
  var isFull: Bool { unsentBytes >= ClientPolicy.capsEditorUnsentBytes }
  var unacknowledgedEdits: [[TextEdit]] { batches[acknowledged...].map(\.edits) }

  /// Takes a keystroke. While nothing is being sent, characters typed one after the other are
  /// one batch, so an hour without the engine is not an hour of requests afterwards.
  mutating func append(_ edits: [TextEdit], base: String, seenDiskRevision: String) {
    if !hasUnacknowledged { self.base = base }
    self.seenDiskRevision = seenDiskRevision
    (closeConfirmed, closeStopped) = (false, false)
    if halt != nil, hasUnacknowledged, let last = batches.last, !last.attempted,
      let joined = Self.joined(last.edits, edits)
    {
      unsentBytes += Batch.bytes(joined) - Batch.bytes(last.edits)
      batches[batches.count - 1].edits = joined
    } else {
      unsentBytes += Batch.bytes(edits)
      batches.append(Batch(edits: edits))
    }
  }

  /// The wait before a try that nobody asked for; nil while one is on its way already. After no
  /// answer in time the request itself was the wait. An answer that cannot be read comes at once
  /// and would come again, with everything sent each time, so those tries come further apart
  /// until one is taken.
  mutating func takeRetry(afterNoAnswer: Bool) -> Duration? {
    guard !retryWaits else { return nil }
    retryWaits = true
    return afterNoAnswer ? .milliseconds(ClientPolicy.editorSaveRetryMs) : backoff.next()
  }

  mutating func sending() {
    batches[acknowledged].attempted = true
    refusalReason = nil
  }

  mutating func acknowledge(revision: String) {
    batches[acknowledged].revision = revision
    unsentBytes -= Batch.bytes(batches[acknowledged].edits)
    (failureTold, closeStopped) = (false, false)
    backoff.reset()
    acknowledged += 1
    placings = 0
    if !hasUnacknowledged { waitedForConnection = false }
    base = revision
  }

  /// Whether the edits may be put on the text another writer made of theirs: only what was typed
  /// on the connection that refused it, and not without end while the other goes on writing.
  var mayBePlaced: Bool { !waitedForConnection && placings < 2 }

  /// Names the unacknowledged edits on `read`, `shift` lines further down, under new keys. The
  /// acknowledged ones are in it.
  mutating func place(on read: FileReadResult, movedBy shift: Int) {
    batches = unacknowledgedEdits.map { Batch(edits: $0.map { $0.moved(by: shift) }) }
    (acknowledged, shown) = (0, 0)
    (page, base) = (read, read.file.revision)
    placings += 1
  }

  /// The person saw the disk's version of `file` and keeps their own.
  mutating func chooseDraft(over file: FileDocument) { seenDiskRevision = file.diskRevision }

  /// The next connection will not send these edits by itself, or a close could not on this one: a
  /// pane that closes loses them, so the person is asked.
  var needsWordToClose: Bool {
    hasUnacknowledged && (halt == .conflict || halt == .refused || closeStopped)
  }

  /// A conflict that came after the last keystroke: what was typed before it is no answer to it.
  func meetsUnseenConflict(_ file: FileDocument) -> Bool {
    file.conflicted && file.diskRevision != seenDiskRevision
  }

  /// Whether a page of `revision` is the text these edits continue. One the unacknowledged edits
  /// were not typed on is another text: they have no place in it.
  func continues(from revision: String) -> Bool {
    guard hasUnacknowledged, let page = UInt64(revision), let base = UInt64(self.base) else {
      return !hasUnacknowledged
    }
    return page <= base
  }

  /// `read` with every batch in it; nil when one has no place there. What the engine does not have
  /// yet has to be on the page the pane holds: if it is refused, that page is where the person
  /// finds it again.
  func shown(in read: FileReadResult) -> FileReadResult? {
    var page = read
    for (index, batch) in batches.enumerated() {
      guard let made = page.applying(batch.edits, allInside: index >= acknowledged) else {
        return nil
      }
      page = made
    }
    return page
  }

  /// Forgets the batches a page of `revision` has.
  mutating func drop(upTo revision: String) {
    let read = UInt64(revision) ?? 0
    let held = batches[..<acknowledged].prefix(while: {
      $0.revision.flatMap(UInt64.init).map { $0 <= read } ?? true
    }).count
    batches.removeFirst(held)
    acknowledged -= held
    shown = max(0, shown - held)
  }

  /// `edits` typed right after `last` as one edit of the text before both; nil when they are not
  /// plain characters one after the other.
  private static func joined(_ last: [TextEdit], _ edits: [TextEdit]) -> [TextEdit]? {
    guard last.count == 1, edits.count == 1, var edit = last.first, let more = edits.first,
      edit.range.isCaret, more.range.isCaret, !edit.text.contains(where: \.isNewline),
      more.range.start.line == edit.range.start.line,
      Int(more.range.start.column) == Int(edit.range.start.column) + edit.text.utf16.count,
      // The engine bounds the encoded edits, and a character can take several bytes there.
      edit.text.utf8.count + more.text.utf8.count <= ProtocolLimits.editorEditBytes / 8
    else { return nil }
    edit.text += more.text
    return [edit]
  }
}

extension TextEdit {
  fileprivate func moved(by lines: Int) -> TextEdit {
    func moved(_ place: TextPosition) -> TextPosition {
      TextPosition(line: UInt32(clamping: Int(place.line) + lines), column: place.column)
    }
    return TextEdit(
      range: TextRange(start: moved(range.start), end: moved(range.end)), text: text)
  }
}

extension SoyehtProtocol.TextRange {
  fileprivate var isCaret: Bool { start.line == end.line && start.column == end.column }
}

extension FileReadResult {
  /// This page with `edits` made: what the text view shows once a keystroke is typed. The edits
  /// of one keystroke name places in the same text, so they are made from the last to the first.
  /// The work grows with the page (`ProtocolLimits.editorViewportLines` at most), never the file.
  /// An edit outside the page only moves its lines.
  func applying(_ edits: [TextEdit]) -> FileReadResult {
    var page = self
    for edit in Self.lastFirst(edits) { _ = page.apply(edit) }
    return page
  }

  /// The same, or nil when an edit is only partly on this page or, with `allInside`, not on it.
  func applying(_ edits: [TextEdit], allInside: Bool) -> FileReadResult? {
    var page = self
    for edit in Self.lastFirst(edits) {
      switch page.apply(edit) {
      case .inside: break
      case .outside: if allInside { return nil }
      case .across: return nil
      }
    }
    return page
  }

  private enum Place { case inside, outside, across }

  static func lastFirst(_ edits: [TextEdit]) -> [TextEdit] {
    edits.sorted {
      ($0.range.start.line, $0.range.start.column) > ($1.range.start.line, $1.range.start.column)
    }
  }

  private mutating func apply(_ edit: TextEdit) -> Place {
    let (start, end) = (edit.range.start, edit.range.end)
    let typed = edit.text.components(separatedBy: "\n")
    let added = typed.count - 1 - Int(end.line - start.line)
    file.lineCount = UInt32(clamping: Int(file.lineCount) + added)
    if end.line < fromLine {
      // The edit is above the page: the same lines have other numbers.
      fromLine = UInt32(clamping: Int(fromLine) + added)
      renumber(from: 0)
      return .outside
    }
    if start.line >= fromLine, Int(start.line - fromLine) >= lines.count { return .outside }
    guard start.line >= fromLine, Int(end.line - fromLine) < lines.count else { return .across }
    let (first, last) = (Int(start.line - fromLine), Int(end.line - fromLine))
    let head = lines[first].text as NSString
    let tail = lines[last].text as NSString
    var made = typed
    made[0] = head.substring(to: min(Int(start.column), head.length)) + made[0]
    made[made.count - 1] += tail.substring(from: min(Int(end.column), tail.length))
    let highlights = first == last && made.count == 1 ? lines[first].highlights : []
    lines.replaceSubrange(
      first...last,
      with: made.enumerated().map {
        EditorLine(line: start.line + UInt32($0.offset), text: $0.element, highlights: highlights)
      })
    if added != 0 { renumber(from: first + made.count) } else { toLine = fromLine + count }
    return .inside
  }

  private var count: UInt32 { UInt32(clamping: lines.count) }

  private mutating func renumber(from index: Int) {
    for index in index..<max(index, lines.count) {
      lines[index].line = fromLine + UInt32(clamping: index)
    }
    toLine = fromLine + count
  }
}
