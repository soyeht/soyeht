import Foundation
import SoyehtProtocol

/// The sentences waiting to go to one watch, and the ones it has not played yet. The phone keeps
/// at most `watchSentencesAhead` sent and not played (contract 21 section 7), and numbers the
/// sentences of the session from 1.
struct WatchSpeechFlow {
  struct Pending: Equatable {
    let workspaceId: String
    let replyId: String
    let text: String
  }

  private(set) var queue: [Pending] = []
  /// The numbers sent (or being rendered) and not played, oldest first.
  private(set) var unplayed: [Int] = []
  private(set) var lastN = 0
  /// A task is rendering and sending.
  var pumping = false

  mutating func enqueue(_ sentence: Pending) { queue.append(sentence) }

  /// The next sentence to render and its number, when the watch has room for it.
  mutating func reserve() -> (n: Int, sentence: Pending)? {
    guard unplayed.count < ClientPolicy.watchSentencesAhead, !queue.isEmpty else { return nil }
    lastN += 1
    unplayed.append(lastN)
    return (lastN, queue.removeFirst())
  }

  /// Whether sentence `n` is still wanted: it was not stopped while it was being rendered.
  func isLive(_ n: Int) -> Bool { unplayed.contains(n) }

  /// Sentence `n` was played or dropped, which frees it and every sentence below it.
  mutating func played(_ n: Int) { unplayed.removeAll { $0 <= n } }

  /// A sentence could not be sent: it is not owed, and nothing behind it goes to a watch that
  /// cannot be reached.
  mutating func abandon(_ n: Int) {
    played(n)
    queue = []
  }

  /// The person stopped the avatar: nothing waits and nothing is owed. Returns the number of the
  /// last sentence sent, the `upTo` of the stop message.
  mutating func stop() -> Int {
    queue = []
    unplayed = []
    return lastN
  }
}
