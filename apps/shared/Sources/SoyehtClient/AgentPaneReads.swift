import Foundation
import SoyehtProtocol

/// How a client reads what an agent pane shows: its waiting list and its transcript. The two are
/// read in that order and applied in one step, so that a prompt is on screen exactly once.
extension EngineClient {
  typealias WaitingPrompts = (items: [PromptItem], paused: Bool)

  func loadAgentPane(_ paneId: String, replacing: Bool) async throws {
    let revision = connectionRevision
    let conversation = agentPanes[paneId]?.conversation ?? 0
    agentPanes.beginRead(paneId)
    // The queue first. A prompt whose turn starts between the two answers is then in both, and the
    // transcript wins; the other way round it would be in neither.
    let waiting: Result<WaitingPrompts, any Error>
    do { waiting = .success(try await readAgentQueue(paneId)) } catch { waiting = .failure(error) }
    let result = try await request(
      .paneTranscript,
      .encoded(PaneTranscriptParams(paneId: paneId, limit: ClientPolicy.pageSizeTranscript))
    )
    .decoded(PaneTranscriptResult.self)
    guard connected && connectionRevision == revision,
      panes.contains(where: { $0.paneId == paneId && $0.mode == .agent })
    else { return }
    // A conversation started over while the page was on its way is read again by its event.
    guard (agentPanes[paneId]?.conversation ?? 0) == conversation else { return }
    partials.flush()
    // In one step, so that a prompt goes from the waiting list to the transcript with no frame
    // that shows it twice or not at all.
    agentPanes.update(paneId) {
      $0.mergeTranscriptPage(result, replacing: replacing)
      switch waiting {
      case .success(let read): $0.setQueue(read)
      case .failure: $0.setQueue(($0.queue, $0.queuePaused))
      }
    }
    _ = try waiting.get()
    // The pane is read when its queue is too: a failed queue read leaves it for the next one.
    agentPanes.finishRead(paneId)
    if connected && connectionRevision == revision { agentTranscriptRevisions[paneId] = revision }
  }

  /// Reads the waiting list alone. A prompt that left it has started or was removed, and only the
  /// transcript says which: the list shown stays until both are read.
  func loadAgentQueue(_ paneId: String) async throws {
    let waiting = try await readAgentQueue(paneId)
    let listed = Set(waiting.items.map(\.promptId))
    if agentPanes[paneId]?.queue.allSatisfy({ listed.contains($0.promptId) }) ?? true {
      agentPanes.update(paneId) { $0.setQueue(waiting) }
    } else {
      readShownAgent(paneId)
    }
  }

  private func readAgentQueue(_ paneId: String) async throws -> WaitingPrompts {
    var cursor: String?
    var items: [PromptItem] = []
    var paused = false
    repeat {
      let result = try await request(
        .paneQueueList,
        .encoded(
          PaneQueueListParams(paneId: paneId, cursor: cursor, limit: ClientPolicy.pageSizeQueue))
      )
      .decoded(PaneQueueListResult.self)
      items.append(contentsOf: result.items)
      paused = result.paused ?? false
      cursor = result.nextCursor
    } while cursor != nil && items.count < ClientPolicy.capsWaitingMessages
    return (items, paused)
  }
}
