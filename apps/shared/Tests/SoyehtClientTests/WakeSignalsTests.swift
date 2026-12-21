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
      let signals = HandSignals()
      let registry = MachineRegistry(
        local: EngineClient(socket: ""), store: MemoryStore(), launcher: launcher, wake: signals)
      try registry.add(name: "A", target: "a")
      registry.start()
      registry.start()
      #expect(signals.watches == 1)
      // After the third dial the timer waits four seconds; a wake does not.
      #expect(await settles(within: 6000) { launcher.launches.count == 3 })
      try await Task.sleep(for: .milliseconds(100))
      signals.send()
      #expect(await settles(within: 2000) { launcher.launches.count == 4 })
      registry.stop()
      #expect(!signals.watching)
    }
  }
#endif
