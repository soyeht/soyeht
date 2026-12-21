import Foundation

/// Waits until `condition` holds, so a test reads the state after the work it started has landed.
///
/// A count of `Task.yield()` turns says nothing about work that runs on another thread or behind
/// a timer: on a host that is building, the turns pass before that work is scheduled. This waits
/// on the condition itself and gives up only after `timeout` of wall time, which is far past any
/// real run. The condition is read before the deadline is, so a wait that was starved for longer
/// than the deadline still succeeds when the state is there. The caller asserts the state after
/// the wait; the wait itself fails nothing.
@MainActor func settle(
  until condition: @MainActor () -> Bool, timeout: Duration = .seconds(120)
) async {
  let clock = ContinuousClock()
  let deadline = clock.now.advanced(by: timeout)
  var turns = 0
  while !condition() {
    if clock.now >= deadline { return }
    turns += 1
    if turns <= 20 {
      await Task.yield()
    } else {
      do { try await Task.sleep(for: .milliseconds(1)) } catch { return }
    }
  }
}
