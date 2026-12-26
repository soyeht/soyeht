import Dispatch
import Foundation
import SoyehtProtocol
import os

private let audioLogger = Logger(subsystem: "com.soyeht.next", category: "audio")

/// Where every call runs that the system's audio can hold: making, preparing, starting and
/// stopping a player or an audio engine, opening the microphone, taking and giving back the audio
/// session of an iPhone. The system starts and stops the hardware inside those calls, and it can
/// hold one for minutes (a permission prompt that waits, a device that does not answer), so none
/// of them runs on the main actor. What owns such an object is isolated to this actor, and the
/// compiler then refuses a call from anywhere else.
///
/// It has a thread of its own, not one of the pool's: a call that is held holds that thread and
/// nothing else. It is reached through `SystemAudioLine`, which hands it one call at a time.
@globalActor package actor SystemAudio {
  package static let shared = SystemAudio()

  private let queue = DispatchSerialQueue(
    label: "com.soyeht.next.system-audio", qos: .userInitiated)

  package nonisolated var unownedExecutor: UnownedSerialExecutor {
    queue.asUnownedSerialExecutor()
  }
}

/// The calls that wait for `SystemAudio`, in order. One is with the system at a time.
///
/// Nothing piles up behind a call the system holds. What waits is bounded by what is alive: a
/// start whose caller still waits for it (it leaves the line when its caller gives up, at the
/// latest at its deadline), and one stop for each thing that was open. Once a start has met its
/// deadline the line is `isHeld`, and a new start is refused at once, without a call, a task or a
/// place in the line, until the system has let go.
@MainActor package final class SystemAudioLine {
  package static let shared = SystemAudioLine()

  private struct Call {
    let id: Int
    let work: @MainActor () async -> Void
  }

  /// How long the system may take for a start, and for telling the end of a speech after it.
  package static let startDeadline = Duration.milliseconds(ClientPolicy.voiceStartDeadlineMs)

  /// Returns when the time has passed; throws when it is cancelled.
  private let wait: @Sendable (Duration) async throws -> Void
  private var waiting: [Call] = []
  private var busy = false
  private var calls = 0
  /// The system has a call that outlived the deadline of a start.
  package private(set) var isHeld = false

  /// How many calls wait for the one the system has.
  package var waitingCalls: Int { waiting.count }
  /// The system has nothing of this line, and nothing waits for it.
  package var isIdle: Bool { !busy && waiting.isEmpty }

  /// A test passes a clock of its own. Time the computer slept is not time the system took.
  package init(
    wait: @escaping @Sendable (Duration) async throws -> Void = {
      try await Task.sleep(for: $0, clock: .suspending)
    }
  ) {
    self.wait = wait
  }

  /// Runs `work` when the time has passed, unless the task is cancelled first.
  package func after(
    _ time: Duration, _ work: @escaping @MainActor () -> Void
  ) -> Task<Void, Never> {
    Task { [wait] in
      do { try await wait(time) } catch { return }
      work()
    }
  }

  /// Runs `work` on `SystemAudio` after what waits, and returns at once.
  package func run(_ work: @escaping @SystemAudio @Sendable () -> Void) {
    _ = enqueue { await work() }
  }

  fileprivate func enqueue(_ work: @escaping @MainActor () async -> Void) -> Int {
    calls += 1
    waiting.append(Call(id: calls, work: work))
    next()
    return calls
  }

  /// Takes a call that has not begun out of the line.
  fileprivate func drop(_ id: Int) { waiting.removeAll { $0.id == id } }

  /// A start met its deadline: the system has held a call for at least that long.
  fileprivate func startExpired() {
    guard busy, !isHeld else { return }
    isHeld = true
    audioLogger.error("audio.start_held deadline_ms=\(ClientPolicy.voiceStartDeadlineMs)")
  }

  private func next() {
    guard !busy, !waiting.isEmpty else { return }
    busy = true
    let call = waiting.removeFirst()
    Task {
      await call.work()
      busy = false
      if isHeld { audioLogger.notice("audio.start_released") }
      isHeld = false
      next()
    }
  }
}

/// One thing of the system's audio that is started and later stopped (a player, an audio engine),
/// from the request to start it. The main actor holds this and waits for `opened`; it never waits
/// for the system.
///
/// A start is given up when it meets its deadline (`opened` throws the refusal) or when `close` is
/// called (`opened` throws `CancellationError`); both return at once. A start that comes back after
/// that is stopped where it came back, before anything else runs. The owner calls `close` when it
/// is done; one that is dropped without it is stopped too (`SystemAudioReturn`).
@MainActor package final class SystemAudioUse<Device: Sendable> {
  package typealias Make = @SystemAudio @Sendable () throws -> Device
  /// The second argument throws when the start was given up: it is asked between two calls the
  /// system can hold, so that what comes back late goes no further.
  package typealias Start = @SystemAudio @Sendable (Device, () throws -> Void) throws -> Void
  package typealias Stop = @SystemAudio @Sendable (Device) -> Void

  private enum Phase { case opening, open, ended }

  /// What was started, from the moment the system has started it until `close`.
  package private(set) var device: Device?
  private var phase = Phase.opening
  private var failure: (any Error)?
  private let line: SystemAudioLine
  private let refusal: any Error
  private let slot: SystemAudioSlot<Device>
  private let giveBack = SystemAudioReturn()
  private var call: Int?
  private var timer: Task<Void, Never>?
  private var waiters: [CheckedContinuation<Void, Never>] = []

  /// Asks for the start. `stop` runs for everything `make` made, also when `start` threw.
  package init(
    on line: SystemAudioLine, orThrow refusal: any Error, make: @escaping Make,
    start: @escaping Start, stop: @escaping Stop
  ) {
    self.line = line
    self.refusal = refusal
    slot = SystemAudioSlot(make: make, start: start, stop: stop)
    guard !line.isHeld else {
      phase = .ended
      failure = refusal
      return
    }
    call = line.enqueue { await self.open() }
    timer = line.after(SystemAudioLine.startDeadline) { [weak self] in self?.expire() }
  }

  /// The start was given to the line. One that was refused at once asked the system for nothing,
  /// so there is nothing to give back.
  package var wasAsked: Bool { call != nil }

  /// The slot has the last reference to the device, and lets go of it on the thread of the audio.
  /// Not an `isolated deinit`: the optimizer of Swift 6.3.3 crashed on the one this generic class had.
  deinit { device = nil }

  /// Returns when the start is over, whatever became of it.
  package func settled() async {
    if phase == .opening { await withCheckedContinuation { waiters.append($0) } }
  }

  /// Returns when the system has started it, and throws when it did not.
  package func opened() async throws {
    await settled()
    if let failure { throw failure }
    guard phase == .open else { throw CancellationError() }
  }

  /// Stops it, or gives its start up. Returns at once.
  package func close() {
    switch phase {
    case .opening:
      giveUp(CancellationError())
    case .open:
      phase = .ended
      device = nil
      giveBack.run()
    case .ended: break
    }
  }

  private func expire() {
    guard phase == .opening else { return }
    line.startExpired()
    giveUp(refusal)
  }

  private func giveUp(_ reason: any Error) {
    slot.unwanted.withLock { $0 = true }
    if let call { line.drop(call) }
    failure = reason
    settle(.ended)
  }

  private func settle(_ outcome: Phase) {
    phase = outcome
    timer?.cancel()
    timer = nil
    let resumed = waiters
    waiters = []
    for waiter in resumed { waiter.resume() }
  }

  private func open() async {
    do {
      guard let made = try await slot.open() else { return }
      giveBack.work = { [line, slot] in line.run { slot.close() } }
      guard phase == .opening else {
        // Given up in the moment between the start and this line.
        giveBack.run()
        return
      }
      device = made
      settle(.open)
    } catch {
      guard phase == .opening else { return }
      failure = error
      settle(.ended)
    }
  }
}

/// What is owed to the system once a `SystemAudioUse` has started something: it is done once, when
/// the use is closed or, when nobody closed it, when the use is dropped, from whatever thread. It is
/// a class of its own, and not generic, so that its `deinit` can run on the main actor.
@MainActor private final class SystemAudioReturn {
  var work: (@MainActor () -> Void)?

  isolated deinit { run() }

  func run() {
    let owed = work
    work = nil
    owed?()
  }
}

/// The side of a `SystemAudioUse` that the system's calls run on. It holds what was made, so the
/// last reference to it goes there too: letting go of a player or an engine can wait for the
/// system as stopping it does.
@SystemAudio private final class SystemAudioSlot<Device: Sendable> {
  nonisolated let unwanted = OSAllocatedUnfairLock(initialState: false)
  private let make: SystemAudioUse<Device>.Make
  private let start: SystemAudioUse<Device>.Start
  private let stop: SystemAudioUse<Device>.Stop
  private var device: Device?

  nonisolated init(
    make: @escaping SystemAudioUse<Device>.Make, start: @escaping SystemAudioUse<Device>.Start,
    stop: @escaping SystemAudioUse<Device>.Stop
  ) {
    self.make = make
    self.start = start
    self.stop = stop
  }

  /// What was started, or nil when it was given up and has been stopped here.
  func open() throws -> Device? {
    guard !isUnwanted else { return nil }
    let made = try make()
    do {
      try checkWanted()
      try start(made) { try checkWanted() }
    } catch {
      stop(made)
      throw error
    }
    guard !isUnwanted else {
      stop(made)
      return nil
    }
    device = made
    return made
  }

  func close() {
    guard let device else { return }
    self.device = nil
    stop(device)
  }

  private var isUnwanted: Bool { unwanted.withLock { $0 } }

  private func checkWanted() throws {
    if isUnwanted { throw CancellationError() }
  }
}
