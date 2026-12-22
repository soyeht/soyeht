#if os(macOS)
  import Foundation
  import Testing

  @testable import SoyehtClient

  /// Signals a test sends by hand.
  private final class HandSignals: WakeSignals, @unchecked Sendable {
    private let lock = NSLock()
    private var signal: (@Sendable () -> Void)?
    private var watched = 0

    var watches: Int { lock.withLock { watched } }
    var watching: Bool { lock.withLock { signal != nil } }

    func watch(_ signal: @escaping @Sendable () -> Void) -> @Sendable () -> Void {
      lock.withLock {
        watched += 1
        self.signal = signal
      }
      return { [weak self] in self?.lock.withLock { self?.signal = nil } }
    }

    func send() { lock.withLock { signal }?() }
  }

  /// Time a test holds: it passes only when the test says, and `looks` counts the times a waiting
  /// client looked for a wake.
  private final class HandClock: @unchecked Sendable {
    private let lock = NSLock()
    private var instant = ContinuousClock.now
    private var slept = 0

    var looks: Int { lock.withLock { slept } }
    func pass(_ duration: Duration) { lock.withLock { instant = instant.advanced(by: duration) } }

    var rest: RestClock {
      RestClock(
        now: { self.lock.withLock { self.instant } },
        sleep: { _ in
          self.lock.withLock { self.slept += 1 }
          try await Task.sleep(for: .milliseconds(2))
        })
    }
  }

  @MainActor @Suite struct WakeRules {
    @Test func theSignalsOfOneWakeAreOneWake() async throws {
      let settler = WakeSettler(window: .milliseconds(100))
      var wakes = 0
      for _ in 0..<5 { settler.signal { wakes += 1 } }
      #expect(wakes == 0)
      #expect(await settles(within: 3000) { wakes == 1 })
      try await Task.sleep(for: .milliseconds(150))
      #expect(wakes == 1)
      settler.signal { wakes += 1 }
      #expect(await settles(within: 3000) { wakes == 2 })
      settler.signal { wakes += 1 }
      settler.cancel()
      try await Task.sleep(for: .milliseconds(150))
      #expect(wakes == 2)
    }

    @Test func aWakeDialsAWaitingMachineWithoutItsWait() async throws {
      let launcher = ScriptedLauncher([{ ScriptedPipe(status: 255) }])
      let (signals, clock) = (HandSignals(), HandClock())
      let registry = MachineRegistry(
        local: EngineClient(socket: ""), store: MemoryStore(), launcher: launcher, wake: signals)
      try registry.add(name: "A", target: "a").client.wake.clock = clock.rest
      registry.start()
      registry.start()
      #expect(signals.watches == 1)
      #expect(await settles(within: 10000) { launcher.launches.count == 1 && clock.looks > 0 })
      // Time is held, so the wait never ends by itself: only the wake can dial again.
      signals.send()
      #expect(await settles(within: 10000) { launcher.launches.count == 2 })
      registry.stop()
      #expect(!signals.watching)
    }

    @Test func aPathThatKeepsChangingDialsOnceInEachFloor() async throws {
      let clock = HandClock()
      let launcher = ScriptedLauncher([{ ScriptedPipe(status: 255) }])
      let client = EngineClient(
        ssh: try #require(SSHTarget(parsing: "ana@box")), launcher: launcher)
      client.wake.clock = clock.rest
      defer { client.stop() }
      client.start()
      /// `count` dials, and still `count` after the waiting client has looked again.
      func dials(_ count: Int) async -> Bool {
        guard await settles(within: 10000, { launcher.launches.count == count }) else {
          return false
        }
        let seen = clock.looks
        return await settles(within: 10000) { clock.looks >= seen + 3 }
          && launcher.launches.count == count
      }
      #expect(await dials(1))
      client.systemWoke()
      #expect(await dials(2))
      for _ in 0..<10 { client.systemWoke() }
      #expect(await dials(2))
      // The waits still dial, from their start: one second, then two.
      clock.pass(ReconnectBackoff.first)
      #expect(await dials(3))
      clock.pass(ReconnectBackoff.first * 2)
      #expect(await dials(4))
      client.systemWoke()
      #expect(await dials(4))
      clock.pass(WakeState.dialFloor - ReconnectBackoff.first * 3 - .milliseconds(1))
      #expect(await dials(4))
      clock.pass(.milliseconds(1))
      #expect(await dials(5))
    }

    @Test func aPersonsTryAgainDialsInsideTheFloorAndSaysThatItIsDialling() async throws {
      let clock = HandClock()
      let launcher = ScriptedLauncher([
        { ScriptedPipe(status: 255) }, { ScriptedPipe(status: 255) }, { ScriptedPipe(ends: false) },
      ])
      let registry = MachineRegistry(
        local: EngineClient(socket: ""), store: MemoryStore(), launcher: launcher,
        wake: HandSignals())
      let handle = try registry.add(name: "A", target: "a")
      let client = handle.client
      client.wake.clock = clock.rest
      registry.start()
      defer { registry.stop() }
      /// The machine is out of reach, `count` dials were made and the client waits for the next.
      func waiting(after count: Int) async -> Bool {
        guard
          await settles(
            within: 10000,
            {
              launcher.launches.count == count && handle.status.state == .notReachable
                && !handle.status.isDialling
            })
        else { return false }
        let seen = clock.looks
        return await settles(within: 10000) { clock.looks >= seen + 3 }
          && launcher.launches.count == count
      }
      #expect(await waiting(after: 1))
      client.systemWoke()
      #expect(await waiting(after: 2))
      // A wake inside the floor waits for it, and the time is held: nothing dials.
      client.systemWoke()
      #expect(await waiting(after: 2))
      #expect(handle.status.retryTitle == "Try again")
      client.retry()
      // The press is answered at once, before the waiting client has looked for it.
      #expect(handle.status.isDialling && handle.status.retryTitle == "Trying…")
      #expect(await settles(within: 10000) { launcher.launches.count == 3 })
      // A press while a dial is under way adds none, and leaves none for after it.
      client.retry()
      #expect(!client.wake.pressed && handle.status.isDialling)
      try await Task.sleep(for: .milliseconds(100))
      #expect(launcher.launches.count == 3)
    }

    @Test func oneProbeOfALiveRouteIsInFlightAtATime() async throws {
      let client = EngineClient(socket: "")
      client.lifecycle = Task {}
      client.connected = true
      var asked = 0
      var answer: CheckedContinuation<Void, Never>?
      client.requestStub = { _, _ in
        asked += 1
        await withCheckedContinuation { answer = $0 }
        return .object([:])
      }
      for _ in 0..<5 { client.systemWoke() }
      #expect(await settles(within: 10000) { answer != nil })
      client.systemWoke()
      #expect(asked == 1)
      answer?.resume()
      answer = nil
      #expect(await settles(within: 10000) { !client.wake.probing })
      client.systemWoke()
      #expect(await settles(within: 10000) { asked == 2 && answer != nil })
      answer?.resume()
    }
  }
#endif
