import Foundation
import os

/// What the relay logs when something it does fails: the name of what failed and the kind of the
/// error, never its text (a text can carry what the person said or a path), and once for each
/// name, so a link that fails again and again writes one line.
enum WatchLog {
  private static let reported = OSAllocatedUnfairLock(initialState: Set<String>())

  static func failure(_ event: String, _ error: any Error) {
    guard reported.withLock({ $0.insert(event).inserted }) else { return }
    clientLogger.error(
      "\(event, privacy: .public) kind=\(String(describing: type(of: error)), privacy: .public)")
  }
}
