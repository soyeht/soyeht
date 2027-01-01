import Foundation
import Observation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

private func reading(
  _ provider: UsageProvider = .claude, state: UsageState = .ok, used: Double? = 0.4,
  secondaryUsed: Double? = nil, fetchedAt: String = "2026-09-12T12:00:00Z"
) -> UsageReading {
  UsageReading(
    provider: provider, state: state,
    primary: used.map { UsageWindow(used: $0, resetsAt: "later", label: "Current") },
    secondary: secondaryUsed.map {
      UsageWindow(used: $0, resetsAt: "next week", label: "Weekly")
    },
    source: .claude_cli_usage, fetchedAt: fetchedAt)
}

@MainActor
private final class UsageRefreshProbe {
  private(set) var calls = 0
  private(set) var providers: [UsageProvider?] = []
  let result: UsageRefreshResult

  init(result: UsageRefreshResult) {
    self.result = result
  }

  func run(_ provider: UsageProvider?) async throws -> UsageRefreshResult {
    calls += 1
    providers.append(provider)
    try await Task.sleep(for: .milliseconds(25))
    return result
  }
}

@MainActor
private final class RateLimitRetryProbe {
  private(set) var calls = 0
  private(set) var waits: [UInt32] = []

  func fail(_ retryAfterSec: UInt32) async throws {
    calls += 1
    throw ClientFailure.remote(
      ErrorKind.rate_limited.rawValue, "wait", retryAfterSec: retryAfterSec)
  }

  func wait(_ seconds: UInt32) async throws {
    waits.append(seconds)
  }
}

@Test func usagePresentationClosesThresholdsAndStaleDisplay() {
  #expect(UsagePresentation(reading(used: 0.49)).band == .success)
  #expect(UsagePresentation(reading(used: 0.50)).band == .warning)
  #expect(UsagePresentation(reading(used: 0.80)).band == .warning)
  #expect(UsagePresentation(reading(used: 0.81)).band == .danger)
  #expect(UsagePresentation(reading(state: .stale)).percentage == "40%")
  #expect(UsagePresentation(reading(state: .stale)).isStale)
  #expect(UsagePresentation(reading(state: .unavailable, used: nil)).fraction == nil)
}

@Test func usageBandIsTheSingleThresholdRule() {
  #expect(UsageBand(usedFraction: 0) == .success)
  #expect(UsageBand(usedFraction: 0.19) == .success)
  #expect(UsageBand(usedFraction: 0.499) == .success)
  #expect(UsageBand(usedFraction: 0.5) == .warning)
  #expect(UsageBand(usedFraction: 0.8) == .warning)
  #expect(UsageBand(usedFraction: 0.801) == .danger)
  #expect(UsageBand(usedFraction: 1.4) == .danger)
  #expect(UsageBand(usedFraction: -0.2) == .success)
}

@MainActor @Test func usageBandDrawsWithThePaletteRoles() {
  #expect(UsageBand.success.color == SoyehtThemeColors.success)
  #expect(UsageBand.warning.color == SoyehtThemeColors.warning)
  #expect(UsageBand.danger.color == SoyehtThemeColors.danger)
}

@Test func ringStatesKeepTheLastKnownBandMutedAndDimAnEmptyRing() {
  let current = UsagePresentation(reading(.codex, used: 0.19))
  #expect(current.band == .success)
  #expect(current.emphasis == .current)
  #expect(current.emphasis.arcOpacity == 1)

  let stale = UsagePresentation(reading(.codex, state: .stale, used: 0.19))
  #expect(stale.band == .success)
  #expect(stale.percentage == "19%")
  #expect(stale.emphasis == .lastKnown)
  #expect(stale.emphasis.arcOpacity > 0 && stale.emphasis.arcOpacity < 1)
  #expect(stale.emphasis.ringOpacity == 1)
  #expect(UsagePresentation(reading(state: .stale, used: 0.9)).band == .danger)

  let unchecked = UsagePresentation(
    UsageReading(
      provider: .claude, state: .unavailable, unavailableReason: .not_checked,
      source: .claude_desktop_cache, fetchedAt: ""))
  #expect(unchecked.band == nil)
  #expect(unchecked.percentage == "—")
  #expect(unchecked.emphasis == .none)
  #expect(unchecked.emphasis.ringOpacity < 1)
  for state in [UsageState.login_needed, .no_access] {
    #expect(UsagePresentation(reading(state: state, used: nil)).emphasis == .none)
  }
}

@Test func aKeptReadingSaysWhyTheLatestRefreshFailed() {
  let kept = UsageReading(
    provider: .claude, state: .stale, unavailableReason: .rate_limited,
    secondary: UsageWindow(used: 0.3, resetsAt: "later", label: "Weekly"),
    source: .claude_oauth_endpoint, fetchedAt: "2026-09-23T12:00:00Z")
  let presentation = UsagePresentation(kept)
  #expect(presentation.emphasis == .lastKnown)
  #expect(presentation.percentage == "30%")
  #expect(
    presentation.staleHint
      == "Latest refresh: Claude is limiting usage requests; retrying later.")
  #expect(UsagePresentation(reading(.codex, state: .stale)).staleHint == nil)
  #expect(UsagePresentation(reading(.codex, state: .ok)).staleHint == nil)
  let signedOut = UsageReading(
    provider: .cursor, state: .login_needed, unavailableReason: .login_needed,
    source: .cursor_app_login, fetchedAt: "")
  #expect(UsagePresentation(signedOut).unavailableMessage == "Sign in to Cursor in your terminal.")
  let generic = UsageReading(
    provider: .codex, state: .unavailable, source: .codex_app_server, fetchedAt: "")
  #expect(UsagePresentation(generic).unavailableMessage == "Usage is unavailable.")
}

@Test func everySourceNamesWhereTheReadingCameFrom() {
  let sources: [UsageSource] = [
    .claude_oauth_endpoint, .claude_cli_usage, .claude_web, .codex_access_token,
    .codex_account_endpoint, .codex_app_server, .cursor_app_login, .cursor_cli_login,
    .cursor_browser_cookies, .opencode_go_allowance, .opencode_zai_plan, .opencode_local_history,
  ]
  #expect(Set(sources.map(\.displayName)).count == sources.count)
}

@Test func usageUnavailableReasonIsTypedAndSafeForDisplay() {
  let unchecked = UsageReading(
    provider: .codex, state: .unavailable, unavailableReason: .not_checked,
    source: .codex_app_server, fetchedAt: "")
  #expect(UsagePresentation(unchecked).unavailableMessage == "Usage has not been checked yet.")
  let missing = UsageReading(
    provider: .codex, state: .unavailable, unavailableReason: .tool_not_found,
    source: .codex_app_server, fetchedAt: "2026-09-23T12:00:00Z")
  #expect(UsagePresentation(missing).unavailableMessage == "Codex not found on the computer.")
  let failed = UsageReading(
    provider: .codex, state: .unavailable, unavailableReason: .app_server_failed,
    source: .codex_app_server, fetchedAt: "2026-09-23T12:00:00Z")
  #expect(
    UsagePresentation(failed).unavailableMessage == "Codex app server could not provide usage.")
}

@Test func usageDetailsClickRefreshesOnlyUncheckedOrStaleForEveryProvider() {
  for provider in [UsageProvider.claude, .codex, .cursor, .opencode] {
    let source: UsageSource? =
      switch provider {
      case .claude: .claude_desktop_cache
      case .codex: .codex_app_server
      case .cursor: .cursor_current_period
      case .opencode: .opencode_local_history
      case .antigravity: nil  // a mark and no meter: it has no source to read
      }
    guard let source else { continue }
    let unchecked = UsageReading(
      provider: provider, state: .unavailable, unavailableReason: .not_checked,
      source: source, fetchedAt: "")
    let stale = UsageReading(
      provider: provider, state: .stale, source: source,
      fetchedAt: "2026-09-23T12:00:00Z")
    let current = UsageReading(
      provider: provider, state: .ok, source: source,
      fetchedAt: "2026-09-23T12:00:00Z")
    let failed = UsageReading(
      provider: provider, state: .unavailable, unavailableReason: .tool_not_found,
      source: source, fetchedAt: "2026-09-23T12:00:00Z")
    #expect(UsageDetailsRefreshPolicy.shouldRefresh(unchecked))
    #expect(UsageDetailsRefreshPolicy.shouldRefresh(stale))
    #expect(!UsageDetailsRefreshPolicy.shouldRefresh(current))
    #expect(!UsageDetailsRefreshPolicy.shouldRefresh(failed))
  }
}

@Test func usageRingsPreferWeeklyForClaudeAndCodex() {
  #expect(UsagePresentation(reading(.claude, used: 0.1, secondaryUsed: 0.6)).fraction == 0.6)
  #expect(UsagePresentation(reading(.codex, used: 0.2, secondaryUsed: 0.7)).fraction == 0.7)
  #expect(UsagePresentation(reading(.cursor, used: 0.3, secondaryUsed: 0.8)).fraction == 0.3)
  #expect(UsagePresentation(reading(.claude, used: 0.4)).fraction == 0.4)
}

@Test func codexRingFindsWeeklyInEitherWindowPosition() {
  let reading = UsageReading(
    provider: .codex, state: .ok,
    primary: UsageWindow(used: 0.8, resetsAt: "next week", label: "Weekly"),
    secondary: UsageWindow(used: 0.2, resetsAt: "soon", label: "Current window"),
    source: .codex_app_server, fetchedAt: "2026-09-15T12:00:00Z")
  #expect(UsagePresentation(reading).fraction == 0.8)
  #expect(UsagePresentation(reading).displayedWindow?.label == "Weekly")
}

@Test func usageTimestampsAcceptProviderFractionalSeconds() {
  #expect(UsageTimestamp.date(from: "2026-09-15T12:10:15.045Z") != nil)
  #expect(UsageTimestamp.date(from: "2026-09-15T12:10:15Z") != nil)
  #expect(UsageTimestamp.date(from: "invalid") == nil)
}

@MainActor @Test func usageEventReplacesOnlyItsProviderAndKeepsCatalogueOrder() throws {
  let client = EngineClient(socket: "/tmp/sn-usage-replica/engine.sock")
  client.usage.readings = [reading(.cursor, used: 0.2), reading(.claude, used: 0.3)]
  try client.applyUsageEvent(
    .encoded(
      UsageChangedEvent(
        eventId: "1", at: "2026-09-12T12:00:01Z", provider: .codex, state: .ok,
        primary: UsageWindow(used: 0.7, resetsAt: "later", label: "Current"),
        source: .codex_app_server, fetchedAt: "2026-09-12T12:00:01Z")))

  #expect(client.usage.readings.map(\.provider) == [.claude, .codex, .cursor])
  #expect(client.usage.readings[1].primary?.used == 0.7)
}

@MainActor @Test func anActivityEventReachesTheReplicaAndSortsOpenCodeLast() throws {
  let client = EngineClient(socket: "/tmp/sn-usage-activity/engine.sock")
  client.usage.readings = [reading(.cursor, used: 0.2)]
  try client.applyUsageEvent(
    .encoded(
      UsageChangedEvent(
        eventId: "3", at: "2026-11-01T12:00:01Z", provider: .opencode, state: .ok,
        activity: UsageActivity(
          label: "Last 7 days on this device", tokens: 1_234_567, costUsd: 3.4),
        source: .opencode_local_history, fetchedAt: "2026-11-01T12:00:01Z")))
  #expect(client.usage.readings.map(\.provider) == [.cursor, .opencode])
  let opencode = try #require(client.usage.readings.last)
  #expect(opencode.activity?.tokens == 1_234_567)
  #expect(UsagePresentation(opencode).fraction == nil)
  #expect(UsagePresentation(opencode).emphasis == .none)
}

@MainActor @Test func usageEventPreservesUnavailableReasonWithoutFreeFormDetails() throws {
  let client = EngineClient(socket: "/tmp/sn-usage-reason/engine.sock")
  try client.applyUsageEvent(
    .encoded(
      UsageChangedEvent(
        eventId: "2", at: "2026-09-23T12:00:01Z", provider: .codex,
        state: .unavailable, unavailableReason: .tool_not_found,
        source: .codex_app_server, fetchedAt: "2026-09-23T12:00:01Z")))
  let reading = try #require(client.usage.readings.first)
  #expect(reading.unavailableReason == .tool_not_found)
  #expect(UsagePresentation(reading).unavailableMessage == "Codex not found on the computer.")
}

@MainActor @Test func usageRefreshCoalescesConcurrentCallsAndLeavesTheRateLimitToTheEngine()
  async throws
{
  let fetchedAt = "2026-09-15T12:00:00Z"
  let refreshed = reading(.claude, used: 0.6, fetchedAt: fetchedAt)
  let probe = UsageRefreshProbe(result: UsageRefreshResult(providers: [refreshed]))
  let usage = UsageReplica()

  async let first: Void = usage.refresh(.claude) { provider in
    try await probe.run(provider)
  }
  async let second: Void = usage.refresh(.claude) { provider in
    try await probe.run(provider)
  }
  _ = try await (first, second)

  #expect(probe.calls == 1)
  #expect(usage.readings.first?.primary?.used == 0.6)

  // A recent background reading does not block a manual refresh on the client.
  try await usage.refresh(.claude) { provider in
    try await probe.run(provider)
  }
  #expect(probe.calls == 2)
}

@MainActor @Test func refreshAllDoesNotJoinASingleProviderRefreshWhileSingleJoinsAll()
  async throws
{
  let usage = UsageReplica()
  let probe = UsageRefreshProbe(
    result: UsageRefreshResult(providers: [reading(.claude), reading(.codex)]))

  let single = Task { @MainActor in
    try await usage.refresh(.claude) { try await probe.run($0) }
  }
  while probe.calls < 1 { await Task.yield() }
  try await usage.refresh(nil) { try await probe.run($0) }
  _ = try await single.value
  #expect(probe.providers == [.claude, nil])

  let all = Task { @MainActor in
    try await usage.refresh(nil) { try await probe.run($0) }
  }
  while probe.calls < 3 { await Task.yield() }
  async let againAll: Void = usage.refresh(nil) { try await probe.run($0) }
  async let one: Void = usage.refresh(.codex) { try await probe.run($0) }
  _ = try await (all.value, againAll, one)
  #expect(probe.providers == [.claude, nil, nil])
}

@Test func refreshNoticeExplainsEngineRefusalsInPlainWords() {
  let limited = ClientFailure.remote(ErrorKind.rate_limited.rawValue, "limit", retryAfterSec: 12)
  #expect(UsageReplica.refreshNotice(for: limited) == "Wait 12s before refreshing again.")
  let limitedNoSeconds = ClientFailure.remote(
    ErrorKind.rate_limited.rawValue, "limit", retryAfterSec: nil)
  #expect(
    UsageReplica.refreshNotice(for: limitedNoSeconds) == "Wait a moment before refreshing again.")
  #expect(
    UsageReplica.refreshNotice(for: ClientFailure.disconnected) == "Not connected to the engine.")
}

@Test func readingAgeUsesUpdatedForCurrentAndAsOfForStale() throws {
  let fetchedAt = "2026-09-12T12:00:00Z"
  let base = try #require(UsageTimestamp.date(from: fetchedAt))
  let ok = reading(.claude, state: .ok, fetchedAt: fetchedAt)
  let stale = reading(.claude, state: .stale, fetchedAt: fetchedAt)
  #expect(UsageTimeText.age(of: ok, now: base.addingTimeInterval(5)) == "updated just now")
  #expect(UsageTimeText.age(of: ok, now: base.addingTimeInterval(900)) == "updated 15m ago")
  #expect(UsageTimeText.age(of: stale, now: base.addingTimeInterval(5)).hasPrefix("as of "))
}

@MainActor @Test func usageRefreshWaitsForAnAuthorizedConnection() async {
  let client = EngineClient(socket: "/tmp/sn-usage-before-hello/engine.sock")
  do {
    try await client.refreshUsage(.claude)
    Issue.record("Usage refresh reached the wire before hello completed")
  } catch is ClientFailure {
    #expect(!client.connected)
  } catch {
    Issue.record("Unexpected error: \(error)")
  }
}

@MainActor @Test func usageRefreshRetriesRateLimitOnlyOnceAfterServerDelay() async {
  let probe = RateLimitRetryProbe()
  let client = EngineClient(socket: "/tmp/sn-usage-retry/engine.sock")

  do {
    try await client.refreshUsageAfterRateLimitOnce(
      wait: probe.wait,
      operation: { try await probe.fail(17) })
    Issue.record("The second rate limit should escape instead of looping")
  } catch ClientFailure.remote(let kind, _, let retryAfterSec) {
    #expect(kind == ErrorKind.rate_limited.rawValue)
    #expect(retryAfterSec == 17)
  } catch {
    Issue.record("Unexpected error: \(error)")
  }

  #expect(probe.calls == 2)
  #expect(probe.waits == [17])
}

@MainActor @Test func repeatedDetailsRefreshesQueueAtMostOneDelayedRetryPerProvider() async {
  let probe = RateLimitRetryProbe()
  let client = EngineClient(socket: "/tmp/sn-usage-retry-coalesce/engine.sock")
  var releaseWait: CheckedContinuation<Void, Never>?

  let wait: @MainActor @Sendable (UInt32) async throws -> Void = { seconds in
    try await probe.wait(seconds)
    await withCheckedContinuation { continuation in
      releaseWait = continuation
    }
  }
  let first = Task { @MainActor in
    do {
      try await client.refreshUsageAfterRateLimitOnce(.claude, wait: wait) {
        try await probe.fail(17)
      }
    } catch {}
  }
  while releaseWait == nil { await Task.yield() }

  let second = Task { @MainActor in
    do {
      try await client.refreshUsageAfterRateLimitOnce(.claude, wait: wait) {
        try await probe.fail(17)
      }
    } catch {}
  }
  await Task.yield()
  #expect(probe.waits == [17])
  #expect(probe.calls == 1)

  releaseWait?.resume()
  _ = await (first.value, second.value)
  #expect(probe.waits == [17])
  #expect(probe.calls == 2)
}

@MainActor @Test func resettingTheReplicaForgetsEveryReading() {
  let usage = UsageReplica()
  usage.load([reading(.claude), reading(.codex)])
  #expect(usage.readings.count == 2)
  usage.reset()
  #expect(usage.readings.isEmpty)
}

@MainActor @Test func detailsRefreshOnlyAStaleOrNeverCheckedReading() {
  let usage = UsageReplica()
  usage.load([
    reading(.claude, state: .ok), reading(.codex, state: .stale),
    reading(.cursor, state: .unavailable, used: nil),
  ])
  #expect(!usage.refreshesOnDetailsClick(.claude))
  #expect(usage.refreshesOnDetailsClick(.codex))
  #expect(!usage.refreshesOnDetailsClick(.opencode))
}

@MainActor @Test func aRefreshThatEndsAfterACancellationDoesNotDropTheNewerOneOfItsKey()
  async throws
{
  let fetchedAt = "2026-09-15T12:00:00Z"
  let result = UsageRefreshResult(providers: [reading(.claude, fetchedAt: fetchedAt)])
  let usage = UsageReplica()
  let probe = UsageRefreshProbe(result: result)

  let old = Task { @MainActor in
    try await usage.refresh(.claude) { _ in
      try await Task.sleep(for: .seconds(30))
      return result
    }
  }
  await Task.yield()
  usage.cancelInFlight()
  let newer = Task { @MainActor in
    try await usage.refresh(.claude) { provider in try await probe.run(provider) }
  }
  await Task.yield()
  _ = await old.result
  // The cancelled refresh has finished; the newer one still holds the key, so this joins it.
  try await usage.refresh(.claude) { provider in try await probe.run(provider) }
  _ = try await newer.value

  #expect(probe.calls == 1)
}

@MainActor @Test func aCancelledRefreshThatStillReturnsDoesNotOverwriteReadings() async throws {
  let usage = UsageReplica()
  let stale = UsageRefreshResult(providers: [reading(.claude, used: 0.2)])
  var release: CheckedContinuation<UsageRefreshResult, Never>?

  let owner = Task { @MainActor in
    try await usage.refresh(.claude) { _ in
      await withCheckedContinuation { release = $0 }
    }
  }
  while release == nil { await Task.yield() }
  let joiner = Task { @MainActor in
    try await usage.refresh(.claude) { _ in stale }
  }
  await Task.yield()

  usage.cancelInFlight()
  usage.reset()
  release?.resume(returning: stale)
  _ = try await (owner.value, joiner.value)

  #expect(usage.readings.isEmpty)
}

/// `onChange` runs synchronously on the thread that changes the property; the test reads it right
/// after.
final class ChangeFlag: @unchecked Sendable {
  var fired = false
}

@MainActor func fires(
  watching read: @MainActor () -> Void, whenChanging change: @MainActor () -> Void
) -> Bool {
  let flag = ChangeFlag()
  withObservationTracking {
    read()
  } onChange: {
    flag.fired = true
  }
  change()
  return flag.fired
}

@MainActor @Test func theClientObservesItsUsageReadingsAndNotItsPanesThroughThem() {
  let client = EngineClient(socket: "/tmp/sn-usage-observation/engine.sock")

  let loadFires = fires(
    watching: { _ = client.usage.readings }, whenChanging: { client.usage.load([reading()]) })
  let resetFires = fires(
    watching: { _ = client.usage.readings }, whenChanging: { client.usage.reset() })
  let panesIgnoreUsage = fires(
    watching: { _ = client.panes }, whenChanging: { client.usage.load([reading(.codex)]) })
  let usageIgnoresPanes = fires(
    watching: { _ = client.usage.readings }, whenChanging: { client.panes = [] })

  #expect(loadFires)
  #expect(resetFires)
  #expect(!panesIgnoreUsage)
  #expect(!usageIgnoresPanes)
}

@MainActor @Test func aDisconnectReachesEveryReplicaTheClientLists() {
  let client = EngineClient(socket: "/tmp/sn-usage-replicas/engine.sock")
  #expect(client.replicas.contains { $0 === client.usage })
}

@MainActor @Test func manualRefreshNoticeReportsFailureAndClearsOnSuccess() async {
  let client = EngineClient(socket: "/tmp/sn-usage-manual-notice/engine.sock")
  var seen: [String?] = []
  client.refreshUsageNotice(.claude) { seen.append($0) }
  for _ in 0..<200 where seen.count < 2 { await Task.yield() }
  #expect(seen == [nil, "Not connected to the engine."])

  client.connected = true
  client.requestStub = { _, _ in
    try .encoded(UsageRefreshResult(providers: [reading(.claude, used: 0.5)]))
  }
  seen = []
  client.refreshUsageNotice(.claude) { seen.append($0) }
  for _ in 0..<200 where seen.count < 2 { await Task.yield() }
  #expect(seen == [nil, nil])
}

@MainActor @Test func detailsClickSkipsRateLimitRetryOnceAFreshReadingArrives() async throws {
  let client = EngineClient(socket: "/tmp/sn-usage-details-fresh/engine.sock")
  client.connected = true
  var calls = 0
  var waits: [UInt32] = []
  client.requestStub = { _, _ in
    calls += 1
    if calls == 1 {
      throw ClientFailure.remote(ErrorKind.rate_limited.rawValue, "wait", retryAfterSec: 5)
    }
    return try .encoded(UsageRefreshResult(providers: [reading(.claude, used: 0.9)]))
  }

  client.usage.load([reading(.claude, state: .stale, used: 0.2)])
  try await client.refreshUsageStillOld(.claude) { seconds in
    waits.append(seconds)
    try client.applyUsageEvent(
      .encoded(
        UsageChangedEvent(
          eventId: "fresh-1", at: "2026-09-12T12:00:05Z", provider: .claude, state: .ok,
          primary: UsageWindow(used: 0.5, resetsAt: "later", label: "Current"),
          source: .claude_cli_usage, fetchedAt: "2026-09-12T12:00:05Z")))
  }
  #expect(calls == 1)
  #expect(waits == [5])
  #expect(client.usage.readings.first?.state == .ok)
  #expect(client.usage.readings.first?.primary?.used == 0.5)

  // Still retries once if the reading remained stale through the wait.
  calls = 0
  waits = []
  client.usage.load([reading(.claude, state: .stale, used: 0.2)])
  try await client.refreshUsageStillOld(.claude) { waits.append($0) }
  #expect(calls == 2)
  #expect(waits == [5])
  #expect(client.usage.readings.first?.primary?.used == 0.9)
}
