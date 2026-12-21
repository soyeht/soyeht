import Foundation

#if os(macOS)
  import AppKit
  import Network
  import os
#endif

/// What says that this computer's system woke, or that its network path changed (contract 22,
/// section 8).
public protocol WakeSignals: Sendable {
  /// Calls `signal`, from any thread, at each wake and path change until the returned closure is
  /// called.
  func watch(_ signal: @escaping @Sendable () -> Void) -> @Sendable () -> Void
}

/// Gathers the signals of one wake, which comes with a burst of path changes: the first starts the
/// wait and the ones that come during it are the same wake.
@MainActor final class WakeSettler {
  /// Short of the second within which a waiting route is to be dialling (contract 22, section 8).
  private let window: Duration
  private var pending: Task<Void, Never>?

  init(window: Duration = .milliseconds(500)) { self.window = window }

  func signal(_ wake: @escaping @MainActor () -> Void) {
    guard pending == nil else { return }
    pending = Task { [weak self, window] in
      do { try await Task.sleep(for: window) } catch { return }
      // A cancel that came as the sleep ended: its wake is not one.
      guard !Task.isCancelled else { return }
      self?.pending = nil
      wake()
    }
  }

  func cancel() {
    pending?.cancel()
    pending = nil
  }
}

#if os(macOS)
  /// The Mac's own: `NSWorkspace.didWakeNotification` and the changes of the network path.
  public struct SystemWakeSignals: WakeSignals {
    public init() {}

    public func watch(_ signal: @escaping @Sendable () -> Void) -> @Sendable () -> Void {
      let center = NSWorkspace.shared.notificationCenter
      // The token is only handed back to the center that made it.
      nonisolated(unsafe) let token = center.addObserver(
        forName: NSWorkspace.didWakeNotification, object: nil, queue: nil
      ) { @Sendable _ in signal() }
      let monitor = NWPathMonitor()
      // The first path a monitor reports is the one there is, not a change.
      let last = OSAllocatedUnfairLock<NWPath?>(initialState: nil)
      monitor.pathUpdateHandler = { @Sendable path in
        let changed = last.withLock { previous in
          defer { previous = path }
          return previous != nil && previous != path
        }
        if changed { signal() }
      }
      monitor.start(queue: DispatchQueue(label: "soyeht.wake"))
      return { @Sendable in
        monitor.cancel()
        center.removeObserver(token)
      }
    }
  }
#endif
