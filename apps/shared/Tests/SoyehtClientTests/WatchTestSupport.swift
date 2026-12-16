import Foundation
import Testing

/// Waits, in turns of the loop and not in time, for `condition`; fails when it does not come.
@MainActor func waitUntil(_ condition: @MainActor () -> Bool) async throws {
  for _ in 0..<2_000 where !condition() { try await Task.sleep(for: .milliseconds(5)) }
  #expect(condition())
}
