import Foundation
import os

/// What the relay logs when something it does fails: the name of what failed and the case of the
/// error (its domain and code, never its text: a text can carry what the person said or a path),
/// each time the case changes, so a link that fails again and again writes one line, and writes
/// another when it fails in another way.
enum WatchLog {
  private static let last = OSAllocatedUnfairLock(initialState: [String: String]())

  static func failure(_ event: String, _ error: any Error) {
    let nsError = error as NSError
    let kind = "\(nsError.domain)#\(nsError.code)"
    guard last.withLock({ $0.updateValue(kind, forKey: event) != kind }) else { return }
    clientLogger.error("\(event, privacy: .public) error=\(kind, privacy: .public)")
  }
}
