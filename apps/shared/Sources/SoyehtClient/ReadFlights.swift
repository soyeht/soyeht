import Foundation

/// Runs one load at a time for each key, however often it is asked for. A load asked for while the
/// one of its key is running does not start another: it is remembered, replacing any that was
/// remembered before, and runs once when the running one ends, so it reads what the engine holds
/// by then. A burst of events about one pane (a prompt queued for each of fifty turns) is at most
/// one read in flight and one waiting, instead of a read for each event in the client's line to
/// the engine.
@MainActor final class ReadFlights {
  private var running: Set<String> = []
  private var waiting: [String: @MainActor () async -> Void] = [:]

  var isIdle: Bool { running.isEmpty }

  func run(_ key: String, _ load: @escaping @MainActor () async -> Void) {
    guard running.insert(key).inserted else {
      waiting[key] = load
      return
    }
    Task {
      var next: (@MainActor () async -> Void)? = load
      while let current = next {
        await current()
        next = waiting.removeValue(forKey: key)
      }
      running.remove(key)
    }
  }
}
