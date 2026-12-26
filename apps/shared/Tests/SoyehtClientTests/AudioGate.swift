import Foundation
import Testing
import os

/// A call of the system's audio that does not return until the test lets go, as CoreAudio does
/// when it holds a start. There is one thread for them, so one gate holds at a time. However long
/// the test takes, the call is held: the main actor of the whole suite can be busy for minutes. It
/// ends without `letGo` when the test is over (the gate is gone), and, as a failure, when the main
/// actor is what is held, so that such a run does not hang.
final class AudioGate: Sendable {
  typealias Now = @Sendable () -> SuspendingClock.Instant

  /// How long the main actor may answer nothing before it is a hang and not a busy suite.
  static let silence = Duration.seconds(600)

  /// The side of the gate that the fakes keep. The gate itself is the test's alone.
  let door: Door

  init(now: @escaping Now = { .now }) { door = Door(now: now) }
  deinit {
    door.gone.withLock { $0 = true }
    letGo()
  }

  /// How many calls have come in.
  var entered: Int { door.calls.count }
  /// How many times the main actor answered while a call was held.
  var answers: Int { door.answers.count }

  /// Lets one call go.
  func letGo() { door.opening.signal() }

  final class Door: Sendable {
    fileprivate let calls = Tally()
    fileprivate let answers = Tally()
    fileprivate let opening = DispatchSemaphore(value: 0)
    /// The test is over: no call is held any more, however many come.
    fileprivate let gone = OSAllocatedUnfairLock(initialState: false)
    private let now: Now
    private let heard: OSAllocatedUnfairLock<(at: SuspendingClock.Instant, asked: Bool)>

    fileprivate init(now: @escaping Now) {
      self.now = now
      heard = OSAllocatedUnfairLock(initialState: (now(), false))
    }

    func hold() {
      if !isLetGo() { Issue.record("the main actor was held while the system had a call") }
    }

    /// Waits for the test, and says whether it let go: false when the main actor is silent.
    func isLetGo() -> Bool {
      let begun = now()
      heard.withLock { $0.at = begun }
      calls.add()
      while !gone.withLock({ $0 }),
        opening.wait(timeout: .now() + .milliseconds(100)) == .timedOut
      {
        let (last, asked) = heard.withLock { heard in
          defer { heard.asked = true }
          return heard
        }
        if last.duration(to: now()) > AudioGate.silence { return false }
        if !asked { Task { @MainActor in answer() } }
      }
      return true
    }

    private func answer() {
      let time = now()
      heard.withLock { $0 = (time, false) }
      answers.add()
    }
  }
}

/// A call held on a thread of its own, and what became of it.
private final class Held: Sendable {
  private let result = OSAllocatedUnfairLock<Bool?>(initialState: nil)
  private let over = DispatchSemaphore(value: 0)

  var letGo: Bool? { result.withLock { $0 } }

  init(at door: AudioGate.Door) {
    DispatchQueue.global().async { [result, over] in
      let letGo = door.isLetGo()
      result.withLock { $0 = letGo }
      over.signal()
    }
  }

  /// Holds the calling thread until the call is over.
  func block() { _ = over.wait(timeout: .now() + .seconds(60)) }
}

@MainActor @Test func aHeldCallWaitsForAsLongAsTheMainActorAnswers() async throws {
  let (start, passed) = (SuspendingClock.now, OSAllocatedUnfairLock(initialState: Duration.zero))
  let gate = AudioGate { start.advanced(by: passed.withLock { $0 }) }
  let held = Held(at: gate.door)
  try await waitUntil { gate.entered == 1 }
  // Much longer in all than the silence that ends it, with an answer in each part.
  for _ in 0..<5 {
    let answers = gate.answers
    passed.withLock { $0 += AudioGate.silence * 0.9 }
    try await waitUntil { gate.answers > answers }
    #expect(held.letGo == nil)
  }
  gate.letGo()
  try await waitUntil { held.letGo == true }
}

/// Not async: it holds the main actor, as a fault of the app would.
@MainActor @Test func aHeldCallEndsWhenTheMainActorIsHeldToo() {
  let (start, reads) = (SuspendingClock.now, Tally())
  let gate = AudioGate { start.advanced(by: AudioGate.silence * reads.add()) }
  let held = Held(at: gate.door)
  held.block()
  #expect(held.letGo == false && gate.answers == 0)
}

@MainActor @Test func aHeldCallEndsWhenItsTestIsOver() async throws {
  var gate: AudioGate? = AudioGate()
  let door = try #require(gate?.door)
  let held = Held(at: door)
  try await waitUntil { gate?.entered == 1 }
  gate = nil
  try await waitUntil { held.letGo == true }
  // One that comes after the test: nobody is left to let it go.
  let late = Held(at: door)
  try await waitUntil { late.letGo == true }
}
