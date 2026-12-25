import AVFoundation
import Foundation
import Testing
import os

@testable import SoyehtClient
@testable import SoyehtVoice

/// Counts, from any thread.
final class Tally: Sendable {
  private let state = OSAllocatedUnfairLock(initialState: 0)

  var count: Int { state.withLock { $0 } }

  /// Adds one and says how many there were.
  @discardableResult func add() -> Int {
    state.withLock { count in
      defer { count += 1 }
      return count
    }
  }
}

/// A call of the system's audio that does not return until the test lets go, as CoreAudio does
/// when it holds a start. There is one thread for them, so one gate holds at a time. The wait has an
/// end, which is a failure, so a run in which the main actor is what is held does not hang.
final class AudioGate: Sendable {
  private let calls = Tally()
  private let opening = DispatchSemaphore(value: 0)

  /// How many calls have come in.
  var entered: Int { calls.count }

  func hold() {
    calls.add()
    let end = TestDeadline.loadScaled(TestDeadline.quiet)
    if opening.wait(timeout: .now() + .seconds(Int(end.components.seconds))) == .timedOut {
      Issue.record("the test never let go of the system's call")
    }
  }

  func letGo() { opening.signal() }
}

/// The clock of a line, whose time passes when the test says so: no test waits for a real one.
final class ManualDeadline: Sendable {
  private struct State {
    var asked: [Duration] = []
    var waiting: [AsyncStream<Void>.Continuation] = []
  }
  private let state = OSAllocatedUnfairLock(initialState: State())

  /// Every time that was ever waited for, in order.
  var asked: [Duration] { state.withLock { $0.asked } }
  var armed: Int { asked.count }

  func wait(_ time: Duration) async throws {
    let (passed, continuation) = AsyncStream<Void>.makeStream()
    state.withLock {
      $0.asked.append(time)
      $0.waiting.append(continuation)
    }
    for await _ in passed { return }
    throw CancellationError()
  }

  /// Every time that is waited for now is over.
  func pass() {
    let waiting = state.withLock { state in
      defer { state.waiting = [] }
      return state.waiting
    }
    for continuation in waiting { continuation.yield() }
  }
}

/// The speaker of a test: it opens no audio device, its clock moves when the test moves it, it can
/// refuse to start, and the system can hold its calls.
@SystemAudio final class FakeSpeechPlayer: SpeechPlayer {
  private struct State {
    var time = 0.0
    var playing = false
    var plays = 0
    var stops = 0
    var ended: (@Sendable (Bool) -> Void)?
  }
  nonisolated private let state = OSAllocatedUnfairLock(initialState: State())
  nonisolated let startable: Bool
  nonisolated let duration: TimeInterval = 2
  nonisolated let preparing: AudioGate?
  nonisolated let starting: AudioGate?

  nonisolated init(
    startable: Bool = true, preparing: AudioGate? = nil, starting: AudioGate? = nil
  ) {
    self.startable = startable
    self.preparing = preparing
    self.starting = starting
  }

  nonisolated var currentTime: TimeInterval { state.withLock { $0.time } }
  nonisolated func moveTo(_ time: TimeInterval) { state.withLock { $0.time = time } }
  nonisolated var isPlaying: Bool { state.withLock { $0.playing } }
  /// How many times the system was asked to play it, and to stop it.
  nonisolated var plays: Int { state.withLock { $0.plays } }
  nonisolated var stops: Int { state.withLock { $0.stops } }
  /// The speech is heard to its end, which the system tells on a thread of its own.
  nonisolated func reachEnd() {
    let ended = state.withLock { state in
      state.playing = false
      return state.ended
    }
    DispatchQueue.global().async { ended?(true) }
  }

  func prepareToPlay() -> Bool {
    preparing?.hold()
    return startable
  }

  func play(ended: @escaping @Sendable (Bool) -> Void) -> Bool {
    state.withLock { $0.plays += 1 }
    starting?.hold()
    state.withLock {
      $0.playing = startable
      $0.ended = ended
    }
    return startable
  }

  /// Like the real player, it keeps its position when it stops.
  func stop() {
    state.withLock {
      $0.playing = false
      $0.stops += 1
    }
  }
}

/// An audio engine of a test, for a conversation or for a dictation of its own. It opens nothing.
@SystemAudio final class FakeAudioEngine: ConversationEngine, MicrophoneEngine {
  private struct State {
    var starts = 0
    var stops = 0
    var sink: MicrophoneCapture.Sink?
    var changed: (@Sendable () -> Void)?
  }
  nonisolated private let state = OSAllocatedUnfairLock(initialState: State())
  nonisolated let starting: AudioGate?
  /// Every speech of the conversation is played on this one.
  nonisolated let speaker = FakeSpeechPlayer()

  nonisolated init(starting: AudioGate? = nil) {
    self.starting = starting
  }

  nonisolated var starts: Int { state.withLock { $0.starts } }
  nonisolated var stops: Int { state.withLock { $0.stops } }
  /// A buffer from the microphone, also when the engine was told to stop a moment ago.
  nonisolated func deliver() throws {
    let buffer = try silentBuffer()
    state.withLock { $0.sink }?(buffer)
  }
  nonisolated func change() { state.withLock { $0.changed }?() }

  func start(
    _ sink: @escaping MicrophoneCapture.Sink, changed: @escaping @Sendable () -> Void,
    checkWanted: () throws -> Void
  ) throws {
    state.withLock { $0.changed = changed }
    try start(sink, checkWanted: checkWanted)
  }

  func start(_ sink: @escaping MicrophoneCapture.Sink, checkWanted: () throws -> Void) throws {
    state.withLock {
      $0.starts += 1
      $0.sink = sink
    }
    starting?.hold()
  }

  func stop() { state.withLock { $0.stops += 1 } }
  func player(for speech: SynthesizedSpeech) throws -> any SpeechPlayer { speaker }
}

/// Hands out what a test made, in order, and counts: the last one again when they run out.
final class Supply<Item: Sendable>: Sendable {
  private let items: [Item]
  private let handedOut = Tally()

  init(_ items: Item...) { self.items = items }

  var taken: Int { handedOut.count }

  func next() -> Item { items[min(handedOut.add(), items.count - 1)] }
}
