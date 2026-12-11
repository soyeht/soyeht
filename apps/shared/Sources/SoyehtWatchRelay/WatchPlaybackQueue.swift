import Foundation
import SoyehtProtocol

/// What the watch does with the sentences of a reply, in order (contract 21 section 7). Sentences
/// are numbered by the phone from 1; they are played one at a time in the order of their numbers,
/// whatever order their audio arrives in, and a number that skips is not waited for.
public struct WatchPlaybackQueue: Sendable {
  public enum Action: Equatable, Sendable {
    /// Play the audio of sentence `n`, and say `speechPlayed` when it ends.
    case play(n: Int, text: String, audio: Data)
    /// Sentence `n` has no sound (none came, or it was dropped): say
    /// `speechPlayed` at once so the phone may send another.
    case resolve(n: Int)
  }

  private enum Entry: Sendable {
    /// Its audio is on the way.
    case waiting(text: String)
    case ready(text: String, audio: Data)
    case silent
  }

  private var entries: [Int: Entry] = [:]
  /// Every sentence up to and including this number is resolved.
  private var floor = 0
  private var playing: Int?

  public init() {}

  /// Whether a sentence is playing, or waiting to be: the avatar is speaking.
  public var isSpeaking: Bool { playing != nil || !entries.isEmpty }

  /// The highest number the queue has seen.
  public private(set) var highest = 0

  /// The text of the sentence that plays now.
  public private(set) var playingText: String?

  /// A sentence is announced. `hasAudio` says whether chunks will follow.
  public mutating func announce(n: Int, text: String, hasAudio: Bool) {
    guard n > floor, entries[n] == nil, n != playing else { return }
    entries[n] = hasAudio ? .waiting(text: text) : .silent
    highest = max(highest, n)
  }

  /// The audio of a sentence is whole.
  public mutating func complete(n: Int, audio: Data) {
    guard case .waiting(let text)? = entries[n] else { return }
    entries[n] = .ready(text: text, audio: audio)
  }

  /// The audio of a sentence will not come.
  public mutating func drop(n: Int) {
    guard case .waiting? = entries[n] else { return }
    entries[n] = .silent
  }

  /// The next thing to do, if any: the lowest sentence the watch holds. The numbers can skip (a
  /// sentence the phone could not send, a workspace that was not shown), so a number that is not
  /// held is never waited for; a sentence announced whose audio is on the way is.
  public mutating func next() -> Action? {
    guard playing == nil, let wanted = entries.keys.min() else { return nil }
    switch entries[wanted] {
    case .ready(let text, let audio)?:
      entries[wanted] = nil
      floor = wanted
      playing = wanted
      playingText = text
      return .play(n: wanted, text: text, audio: audio)
    case .silent?:
      entries[wanted] = nil
      floor = wanted
      return .resolve(n: wanted)
    case .waiting?, nil:
      return nil
    }
  }

  /// The sentence that played has ended.
  public mutating func finished(_ n: Int) {
    guard playing == n else { return }
    playing = nil
    playingText = nil
  }

  /// Everything up to `n` is not to be played: the person stopped the avatar. Returns whether the
  /// sentence that was playing is among them.
  @discardableResult
  public mutating func stop(upTo n: Int) -> Bool {
    entries = entries.filter { $0.key > n }
    floor = max(floor, n)
    guard let current = playing, current <= n else { return false }
    playing = nil
    playingText = nil
    return true
  }
}
