import Foundation
import SoyehtProtocol
import SwiftUI

/// The colour band of a used fraction. This is the only place the thresholds live: every ring,
/// bar and dot on the Mac, iPhone and iPad asks it (contract 10 §2).
public enum UsageBand: Sendable, Equatable {
  /// Below 50 %.
  case success
  /// From 50 % to 80 %, both included.
  case warning
  /// Above 80 %.
  case danger

  public init(usedFraction: Double) {
    let fraction = min(max(usedFraction, 0), 1)
    if fraction < ClientPolicy.usageBandWarningFrom {
      self = .success
    } else if fraction <= ClientPolicy.usageBandDangerAbove {
      self = .warning
    } else {
      self = .danger
    }
  }

  /// The palette role of the band. Usage never introduces a colour of its own.
  @MainActor public var color: Color {
    switch self {
    case .success: SoyehtThemeColors.success
    case .warning: SoyehtThemeColors.warning
    case .danger: SoyehtThemeColors.danger
    }
  }
}

/// How far a reading can be trusted at a glance (contract 10 §2, "Ring states").
public enum UsageEmphasis: Sendable, Equatable {
  /// A reading inside the 15-minute freshness window: the band colour at full strength.
  case current
  /// A stale reading, older than 15 minutes or restored after a restart and not yet checked
  /// again: the percentage stays and the arc keeps its band colour, muted.
  case lastKnown
  /// No reading (unchecked, unavailable, sign-in needed, no access): a dimmed ring and "—".
  case none

  /// Opacity of the band-coloured arc.
  public var arcOpacity: Double {
    switch self {
    case .current: 1
    case .lastKnown: ClientPolicy.usageRingLastKnownArcOpacity
    case .none: 0
    }
  }

  /// Opacity of the whole ring, glyph and label included.
  public var ringOpacity: Double { self == .none ? ClientPolicy.usageRingUnavailableOpacity : 1 }
}

public enum UsageTimestamp {
  public static func date(from value: String) -> Date? {
    let fractional = ISO8601DateFormatter()
    fractional.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
    return fractional.date(from: value) ?? ISO8601DateFormatter().date(from: value)
  }
}

public struct UsagePresentation: Sendable {
  public let reading: UsageReading

  public init(_ reading: UsageReading) {
    self.reading = reading
  }

  public var displayedWindow: UsageWindow? {
    switch reading.provider {
    case .claude, .codex, .opencode:
      weeklyWindow ?? reading.secondary ?? reading.primary
    case .cursor, .antigravity:
      reading.primary
    }
  }

  private var weeklyWindow: UsageWindow? {
    [reading.primary, reading.secondary]
      .compactMap { $0 }
      .first { $0.label.lowercased().contains(ClientPolicy.usageWindowWeeklyKeyword) }
  }

  public var fraction: Double? {
    guard reading.state == .ok || reading.state == .stale,
      let used = displayedWindow?.used
    else { return nil }
    return min(max(used, 0), 1)
  }

  public var isStale: Bool { reading.state == .stale }

  /// The band of the displayed window. A stale reading keeps its last known band.
  public var band: UsageBand? { fraction.map(UsageBand.init(usedFraction:)) }

  public var emphasis: UsageEmphasis {
    guard fraction != nil else { return .none }
    return isStale ? .lastKnown : .current
  }

  public var unavailableMessage: String {
    Self.message(for: reading.unavailableReason, provider: reading.provider)
      ?? "Usage is unavailable."
  }

  /// Why a last-known reading was not replaced: the latest refresh failed for this reason.
  public var staleHint: String? {
    guard isStale,
      let reason = Self.message(for: reading.unavailableReason, provider: reading.provider)
    else { return nil }
    return "Latest refresh: \(reason)"
  }

  private static func message(
    for reason: UsageUnavailableReason?, provider: UsageProvider
  ) -> String? {
    switch reason {
    case .not_checked: "Usage has not been checked yet."
    case .no_data: "\(provider.displayName) has no usage data yet."
    case .tool_not_found: "\(provider.displayName) not found on the computer."
    case .app_server_failed: "\(provider.displayName) app server could not provide usage."
    case .invalid_response: "Usage reader returned invalid data."
    case .rate_limited: "\(provider.displayName) is limiting usage requests; retrying later."
    case .network_error: "\(provider.displayName) could not be reached."
    case .login_needed: "Sign in to \(provider.displayName) in your terminal."
    case .no_access: "Soyeht is not allowed to read your \(provider.displayName) sign-in."
    case .source_failed: "\(provider.displayName) could not provide usage."
    case .plan_expired: "\(provider.displayName)'s plan has expired or is not active."
    case .unknown: "Usage is unavailable."
    case nil: nil
    }
  }

  public var percentage: String {
    guard let fraction else { return "—" }
    return "\(Int((fraction * 100).rounded()))%"
  }
}

/// How a provider with no plan limit shows what this device recorded (contract 10 §4). The
/// activity is a count, so it has no percentage and no band; the clients write it the same way
/// (the `activities` cases of `contracts/vectors/usage-presentation.json`).
public enum UsageActivityText {
  /// What the detail shows where a window's reset time would be (`activities.notices.reset`).
  static let reset = "No plan limit"

  /// An exact count under 1,000, then one decimal with K, M or B (a trailing ".0" dropped).
  static func tokens(_ count: Int64) -> String {
    guard count >= 1_000 else { return "\(max(count, 0))" }
    let units: [(scale: Double, suffix: String)] = [(1e3, "K"), (1e6, "M"), (1e9, "B")]
    var text = ""
    for unit in units {
      let value = (Double(count) / unit.scale * 10).rounded() / 10
      text =
        (value == value.rounded() ? "\(Int64(value))" : String(format: "%.1f", value))
        + unit.suffix
      if value < 1_000 { break }
    }
    return text
  }

  /// "1.2M tokens · $3.40": the tokens and, when the provider bills per token, the cost.
  public static func summary(_ activity: UsageActivity) -> String {
    var text = "\(tokens(activity.tokens)) \(activity.tokens == 1 ? "token" : "tokens")"
    if let cost = activity.costUsd { text += " · " + String(format: "$%.2f", cost) }
    return text
  }

  /// The whole line the detail shows: the span, then the summary.
  public static func line(_ activity: UsageActivity) -> String {
    "\(activity.label): \(summary(activity))"
  }
}

public struct ProviderGlyph: View {
  private let provider: UsageProvider

  public init(_ provider: UsageProvider) {
    self.provider = provider
  }

  /// The glyph is the foreground style filled through the icon's alpha, not a template image:
  /// macOS 27 draws a template image lighter than its tint (a dark palette's ink came out
  /// near white), and the mask paints exactly the palette role the caller sets. The icons are
  /// square, so the fill takes the square the template image fitted.
  public var body: some View {
    Rectangle()
      .fill(.foreground)
      .aspectRatio(1, contentMode: .fit)
      .mask {
        Image(provider.resourceName, bundle: .module)
          .resizable()
          .aspectRatio(contentMode: .fit)
      }
  }
}

extension UsageProvider {
  fileprivate var resourceName: String {
    switch self {
    case .claude: "claude"
    case .codex: "codex"
    case .cursor: "cursor"
    case .opencode: "opencode"
    case .antigravity: "antigravity"
    }
  }
}

/// Relative times of usage readings, shared by the Mac balloon and the iPhone detail.
public enum UsageTimeText {
  public static func reset(_ value: String?, now: Date = Date()) -> String {
    guard let value, let date = UsageTimestamp.date(from: value) else {
      return "Reset unavailable"
    }
    let seconds = date.timeIntervalSince(now)
    guard seconds > 0 else { return "Reset due" }
    return "Resets in \(duration(seconds))"
  }

  public static func fetched(_ value: String, now: Date = Date()) -> String {
    guard let date = UsageTimestamp.date(from: value) else { return "time unavailable" }
    let seconds = now.timeIntervalSince(date)
    if seconds < 60 { return "updated just now" }
    return "updated \(duration(seconds)) ago"
  }

  public static func asOf(_ value: String) -> String {
    guard let date = UsageTimestamp.date(from: value) else { return "time unavailable" }
    let formatter = DateFormatter()
    formatter.locale = Locale(identifier: "en_US_POSIX")
    formatter.dateFormat = "HH:mm"
    return "as of \(formatter.string(from: date))"
  }

  /// "updated … ago" for a current reading, "as of HH:mm" for a stale one.
  public static func age(of reading: UsageReading, now: Date = Date()) -> String {
    reading.state == .stale ? asOf(reading.fetchedAt) : fetched(reading.fetchedAt, now: now)
  }

  static func duration(_ seconds: TimeInterval) -> String {
    let minutes = max(1, Int(seconds) / 60)
    if minutes < 60 { return "\(minutes)m" }
    let hours = minutes / 60
    let remainder = minutes % 60
    if hours < 24 { return remainder == 0 ? "\(hours)h" : "\(hours)h \(remainder)m" }
    return "\(hours / 24)d \(hours % 24)h"
  }
}
