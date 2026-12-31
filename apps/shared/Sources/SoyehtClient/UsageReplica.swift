import Foundation
import Observation
import SoyehtProtocol

enum UsageDetailsRefreshPolicy {
  static func shouldRefresh(_ reading: UsageReading) -> Bool {
    reading.state == .stale
      || (reading.state == .unavailable && reading.unavailableReason == .not_checked)
  }
}

/// What the engine last said about each provider's usage, and the rules that keep the readings
/// fresh: one reading per provider in catalogue order, and one refresh in flight per request. The
/// engine owns the 30-second manual refresh limit. It owns no connection: `EngineClient` hands it
/// the engine's answers and the request to refresh with.
@MainActor @Observable
public final class UsageReplica: ClientReplica {
  public internal(set) var readings: [UsageReading] = []
  @ObservationIgnored private var refreshes: [String: InFlightRefresh] = [:]
  @ObservationIgnored private var retries: [String: InFlightRetry] = [:]

  /// A refresh under its key. The identity tells a refresh that finishes after a cancellation and
  /// a reconnect from the newer one that took its key.
  private struct InFlightRefresh {
    let id = UUID()
    let task: Task<UsageRefreshResult, Error>
  }

  /// A delayed rate-limit retry under its key: at most one waits per provider at a time.
  private struct InFlightRetry {
    let id = UUID()
    let task: Task<Void, Error>
  }

  /// Replaces every reading with the engine's list.
  func load(_ providers: [UsageReading]) {
    readings = providers
  }

  func apply(_ event: UsageChangedEvent) {
    replace(
      UsageReading(
        provider: event.provider, state: event.state,
        unavailableReason: event.unavailableReason, primary: event.primary,
        secondary: event.secondary, activity: event.activity, source: event.source,
        fetchedAt: event.fetchedAt))
  }

  private func apply(_ result: UsageRefreshResult) {
    for reading in result.providers { replace(reading) }
  }

  private func replace(_ reading: UsageReading) {
    // One write, so a reader of the readings is told once.
    var next = readings.filter { $0.provider != reading.provider }
    next.append(reading)
    next.sort { $0.provider.order < $1.provider.order }
    readings = next
  }

  func reset() {
    readings = []
  }

  func cancelInFlight() {
    for refresh in refreshes.values { refresh.task.cancel() }
    refreshes.removeAll()
    for retry in retries.values { retry.task.cancel() }
    retries.removeAll()
  }

  /// Whether opening the details of `provider` should refresh its reading.
  func refreshesOnDetailsClick(_ provider: UsageProvider) -> Bool {
    guard let reading = readings.first(where: { $0.provider == provider }) else { return false }
    return UsageDetailsRefreshPolicy.shouldRefresh(reading)
  }

  /// Runs `operation`; when the engine rate-limits it with a delay, waits that long and runs it
  /// once more. At most one delayed retry waits per provider; another call joins it.
  func refreshAfterRateLimitOnce(
    _ provider: UsageProvider?,
    wait: @escaping @MainActor @Sendable (UInt32) async throws -> Void,
    operation: @escaping @MainActor @Sendable () async throws -> Void
  ) async throws {
    let key = provider?.rawValue ?? "all"
    if let active = retries[key] {
      try await active.task.value
      return
    }
    do {
      try await operation()
    } catch let error as ClientFailure {
      guard case .remote(let kind, _, let delay?) = error,
        kind == ErrorKind.rate_limited.rawValue
      else {
        throw error
      }
      if let active = retries[key] {
        try await active.task.value
        return
      }
      let task = Task<Void, Error> { @MainActor in
        try await wait(delay)
        try await operation()
      }
      let retry = InFlightRetry(task: task)
      retries[key] = retry
      defer {
        if retries[key]?.id == retry.id { retries.removeValue(forKey: key) }
      }
      try await task.value
    }
  }

  /// Refreshes `provider` (every provider for `nil`) with `operation`, joining a refresh already
  /// in flight. The engine enforces the per-provider 30-second limit on manual refreshes only.
  func refresh(
    _ provider: UsageProvider?,
    operation: @escaping @MainActor @Sendable (UsageProvider?) async throws -> UsageRefreshResult
  ) async throws {
    if let active = activeRefresh(for: provider) {
      _ = try await active.task.value
      return
    }

    let key = provider?.rawValue ?? "all"
    let task = Task<UsageRefreshResult, Error> { @MainActor in
      try await operation(provider)
    }
    let refresh = InFlightRefresh(task: task)
    refreshes[key] = refresh
    do {
      let result = try await task.value
      if finish(refresh, key: key) { apply(result) }
    } catch {
      finish(refresh, key: key)
      throw error
    }
  }

  /// Plain-words notice shown in Preferences when a manual refresh is refused or fails.
  nonisolated public static func refreshNotice(for error: Error) -> String {
    if case ClientFailure.remote(let kind, _, let retryAfterSec) = error,
      kind == ErrorKind.rate_limited.rawValue
    {
      if let seconds = retryAfterSec, seconds > 0 {
        return "Wait \(seconds)s before refreshing again."
      }
      return "Wait a moment before refreshing again."
    }
    if case ClientFailure.disconnected = error {
      return "Not connected to the engine."
    }
    return "Could not refresh usage."
  }

  /// Forgets `refresh` unless a newer one has taken its key since; returns whether it was still
  /// the active refresh for `key`.
  @discardableResult
  private func finish(_ refresh: InFlightRefresh, key: String) -> Bool {
    guard refreshes[key]?.id == refresh.id else { return false }
    refreshes.removeValue(forKey: key)
    return true
  }

  private func activeRefresh(for provider: UsageProvider?) -> InFlightRefresh? {
    provider.flatMap { refreshes[$0.rawValue] } ?? refreshes["all"]
  }
}

extension UsageProvider {
  fileprivate var order: Int {
    switch self {
    case .claude: 0
    case .codex: 1
    case .cursor: 2
    case .opencode: 3
    case .antigravity: 4
    }
  }
}

extension UsageSource {
  public var displayName: String {
    switch self {
    case .claude_oauth_endpoint: "Claude Code login (OAuth)"
    case .claude_cli_usage: "Claude Code /usage"
    case .claude_web: "claude.ai browser session"
    case .claude_desktop_cache: "Claude Code cache"
    case .codex_access_token: "Codex access token"
    case .codex_account_endpoint: "Codex login (ChatGPT)"
    case .codex_app_server: "Codex app server"
    case .cursor_app_login: "Cursor app login"
    case .cursor_cli_login: "Cursor CLI login"
    case .cursor_browser_cookies: "cursor.com browser session"
    case .cursor_current_period: "Cursor current period"
    case .opencode_go_allowance: "OpenCode Go allowance"
    case .opencode_zai_plan: "GLM Coding Plan quota"
    case .opencode_local_history: "OpenCode history on this device"
    case .unknown: "A source this version does not know"
    }
  }
}
