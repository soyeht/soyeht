import Foundation
import SoyehtProtocol

/// When a document is counted while it is written: once the text has been still for a moment, and
/// once a second while it never is. `contracts/vectors/writing.json`, `counting`, has the cases.
/// Times are milliseconds of one clock.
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

/// The count of one open document.
@MainActor final class WritingCount {
  var clock = WritingCountClock()
  var wait: Task<Void, Never>?
  var isAsking = false

  static var now: Int { Int(ProcessInfo.processInfo.systemUptime * 1000) }
}

extension EngineClient {
  /// The engine has another text of the document than the one that was counted.
  func scheduleWritingCount(_ fileId: String) {
    guard connected, let view = writingDocuments[fileId],
      view.structure != nil || writingCounts[fileId] != nil
    else { return }
    let count = writingCounts[fileId] ?? WritingCount()
    writingCounts[fileId] = count
    let now = WritingCount.now
    let due = count.clock.changed(at: now)
    count.wait?.cancel()
    // The answer asks again.
    guard !count.isAsking else { return }
    guard due > now else { return askWritingCount(fileId, count) }
    count.wait = Task { [weak self] in
      do { try await Task.sleep(for: .milliseconds(due - now)) } catch { return }
      await self?.settleEditorWrites(fileId)
      guard !Task.isCancelled, let self, !count.isAsking else { return }
      self.askWritingCount(fileId, count)
    }
  }

  func stopWritingCount(_ fileId: String) {
    writingCounts.removeValue(forKey: fileId)?.wait?.cancel()
  }

  func stopWritingCounts() { for fileId in writingCounts.keys { stopWritingCount(fileId) } }

  /// Called between two writes. A count is of one revision, so one that is due goes to the engine
  /// before the next write does. Nothing waits for its answer.
  func letWritingCountGoFirst(_ fileId: String) async {
    if writingCounts[fileId]?.isAsking == true { await Task.yield() }
  }

  private func askWritingCount(_ fileId: String, _ count: WritingCount) {
    guard connected, let revision = writingDocuments[fileId]?.document.file.revision else { return }
    count.clock.asked(at: WritingCount.now)
    count.isAsking = true
    Task {
      do { try await readWritingCount(fileId, count, revision: revision) } catch {
        if writingCounts[fileId] === count, !isWritingCountPutOff(fileId, error) {
          settleUnrequested(error, kind: "writing_reload", key: fileId)
        }
      }
      count.isAsking = false
      if writingCounts[fileId] === count, count.clock.isBehind { scheduleWritingCount(fileId) }
    }
  }

  private func readWritingCount(
    _ fileId: String, _ count: WritingCount, revision: String
  ) async throws {
    let result = try await request(
      .writingStructure, .encoded(WritingStructureParams(fileId: fileId, revision: revision))
    ).decoded(WritingStructureResult.self)
    guard result.document.file.revision == revision, writingCounts[fileId] === count,
      writingDocuments[fileId]?.document.file.revision == revision
    else { return }
    writingDocuments[fileId] = WritingDocumentView(document: result.document, structure: result)
  }

  /// Whether a count that failed is no failure to tell: the text changed first, and is counted
  /// when it is still, or it is past what the engine reads, which the pane says until a count
  /// succeeds.
  func isWritingCountPutOff(_ fileId: String, _ error: any Error) -> Bool {
    guard case ClientFailure.remote(let kind, _, _) = error else { return false }
    if kind == ErrorKind.writing_limit_exceeded.rawValue {
      writingDocuments[fileId]?.isPastLimits = true
      return true
    }
    return kind == ErrorKind.stale_version.rawValue
  }
}
