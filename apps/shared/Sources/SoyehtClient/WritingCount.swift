import Foundation
import SoyehtProtocol

/// When a document is counted while it is written: once the text has been still for a moment, and
/// once a second while it never is. While keys wait to be written the engine refuses a count that
/// the next of them overtakes: then the one that comes is that of the text after the last.
/// `contracts/vectors/writing.json`, `counting`, has the cases. Times are milliseconds of one
/// clock.
struct WritingCountClock: Equatable {
  /// The first change that no count was asked for.
  private var waitingSince: Int?
  private var lastAsked: Int?

  /// The text changed: when to ask for its count. At a time that is past, at once; after it, only
  /// if no other change comes first and the engine has every edit by then.
  mutating func changed(at now: Int) -> Int {
    let since = waitingSince ?? now
    waitingSince = since
    let overdue = since + ClientPolicy.writingCountEveryMs
    let earliest = lastAsked.map { $0 + ClientPolicy.writingCountEveryMs } ?? now
    return max(earliest, min(now + ClientPolicy.writingCountStillMs, overdue))
  }

  mutating func asked(at now: Int) { (waitingSince, lastAsked) = (nil, now) }

  /// Whether the text changed since its count was asked for.
  var isBehind: Bool { waitingSince != nil }
}

/// Counts the open documents, each when its clock says so.
@MainActor final class WritingCounts {
  private final class Count {
    var clock = WritingCountClock()
    var wait: Task<Void, Never>?
    var isAsking = false
  }

  private weak var client: EngineClient?
  private var counts: [String: Count] = [:]
  /// The newest page each pane has shown.
  private var drawnRevisions: [String: UInt64] = [:]

  init(_ client: EngineClient) { self.client = client }

  static var now: Int { Int(ProcessInfo.processInfo.systemUptime * 1000) }

  func isAsking(_ fileId: String) -> Bool { counts[fileId]?.isAsking == true }

  func drew(_ fileId: String, revision: UInt64) {
    drawnRevisions[fileId] = max(drawnRevisions[fileId] ?? 0, revision)
  }

  /// Whether the pane drew the page `hold` waits for before the answer of the Undo came.
  func hasDrawn(_ hold: WritingHistoryHold?, of fileId: String) -> Bool {
    guard case .awaitsPage(let wanted) = hold, let drawn = drawnRevisions[fileId] else {
      return false
    }
    return drawn >= wanted
  }

  /// The engine has another text of the document than the one that was counted. With `isReplaced`
  /// the pane shows that text already, under the structure of the one before, and does not wait.
  func textChanged(_ fileId: String, isReplaced: Bool = false) {
    guard let client, client.connected, let view = client.writingDocuments[fileId],
      view.structure != nil || counts[fileId] != nil || isReplaced
    else { return }
    let count = counts[fileId] ?? Count()
    counts[fileId] = count
    let now = Self.now
    let due = count.clock.changed(at: now)
    count.wait?.cancel()
    // The answer asks again.
    guard !count.isAsking else { return }
    guard due > now, !isReplaced else { return ask(fileId, count) }
    count.wait = Task { [weak self, weak client] in
      do { try await Task.sleep(for: .milliseconds(due - now)) } catch { return }
      await client?.settleEditorWrites(fileId)
      guard !Task.isCancelled, let self, !count.isAsking else { return }
      ask(fileId, count)
    }
  }

  func stop(_ fileId: String) {
    counts.removeValue(forKey: fileId)?.wait?.cancel()
    drawnRevisions.removeValue(forKey: fileId)
  }

  func stop() { for fileId in counts.keys { stop(fileId) } }

  /// Called between two writes. A count is of one revision, so one that is due goes to the engine
  /// before the next write does. No write waits for its answer: the engine refuses a count that is
  /// not done when the next write comes.
  func goFirst(_ fileId: String) async { if isAsking(fileId) { await Task.yield() } }

  /// Whether the read of a pane that opens has no structure to give yet, which is no failure: the
  /// text changed first, and is counted once it is still, or it is past what the engine reads.
  func puts(off fileId: String, _ error: any Error) -> Bool {
    guard !isFailure(fileId, error) else { return false }
    counts[fileId] = counts[fileId] ?? Count()
    // One that is past its limits is counted again when its text changes.
    if client?.writingDocuments[fileId]?.isPastLimits != true { textChanged(fileId) }
    return true
  }

  private func ask(_ fileId: String, _ count: Count) {
    // The text of a page with refused edits is counted when the engine's text takes its place.
    guard let client, client.connected, !client.holdsRefusedEdits(fileId),
      let revision = client.writingDocuments[fileId]?.document.file.revision
    else { return }
    count.clock.asked(at: Self.now)
    count.isAsking = true
    Task { [weak self] in
      let failure: (any Error)?
      do {
        let result = try await client.request(
          .writingStructure, .encoded(WritingStructureParams(fileId: fileId, revision: revision))
        ).decoded(WritingStructureResult.self)
        self?.take(result, of: count, revision: revision)
        failure = nil
      } catch { failure = error }
      count.isAsking = false
      guard let self, counts[fileId] === count else { return }
      if let failure, isFailure(fileId, failure) {
        if let view = client.writingDocuments[fileId], view.structure == nil, !view.isPastLimits,
          view.document.kind != .text, !count.clock.isBehind, !(failure is CancellationError)
        {
          let load = BackgroundLoad.writingPane(paneId: view.document.file.paneId)
          client.backgroundLoads[load, default: BackgroundLoadRecord()].failure =
            failure.localizedDescription
        }
        client.settleUnrequested(failure, kind: "writing_reload", key: fileId)
      }
      if count.clock.isBehind { textChanged(fileId) }
    }
  }

  private func take(_ result: WritingStructureResult, of count: Count, revision: String) {
    let fileId = result.document.file.fileId
    guard let client, result.document.file.revision == revision, counts[fileId] === count,
      !client.holdsRefusedEdits(fileId),
      client.writingDocuments[fileId]?.document.file.revision == revision
    else { return }
    client.backgroundLoads[.writingPane(paneId: result.document.file.paneId)]?.failure = nil
    client.acceptWritingStructure(result)
  }

  /// A text that changed before it was counted is no failure, and neither is one past what the
  /// engine reads, which the pane says until a count succeeds.
  private func isFailure(_ fileId: String, _ error: any Error) -> Bool {
    guard case ClientFailure.remote(let kind, _, _) = error else { return true }
    if kind == ErrorKind.writing_limit_exceeded.rawValue {
      client?.writingDocuments[fileId]?.isPastLimits = true
      return false
    }
    return kind != ErrorKind.stale_version.rawValue
  }
}
