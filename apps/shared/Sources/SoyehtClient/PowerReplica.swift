import Foundation
import Observation
import SoyehtProtocol

/// What the engine last said about keeping this computer awake for the agents (contract 27): the
/// state it is in, the battery floor the person chose, and the change the person asked for that
/// the engine has not answered yet. It owns no connection: `EngineClient` hands it the engine's
/// answers and the requests to change the two settings.
@MainActor @Observable
public final class PowerReplica: ClientReplica {
  /// `power.status`, then each `power.changed`; `nil` until the engine said (an engine that does
  /// not know the question).
  public internal(set) var status: PowerStatus?
  /// The setting `power.batteryFloorPercent`: one of `Setting.powerBatteryFloorPercentChoices`.
  public internal(set) var batteryFloorPercent = PowerReplica.defaultBatteryFloorPercent
  /// The value of `power.keepAwake` the person asked for while the engine, which answers after the
  /// system took or let go of the lock, has not answered.
  public internal(set) var pendingKeepAwake: Bool?
  /// Whether this computer's helper for a closed lid waits for the person's approval. The Mac's
  /// helper slice (ADR 0193) sets it; nothing else does, so it stays `false` until that exists.
  public var helperNeedsApproval = false
  /// What turning keep-awake on does for the Mac's helper: the helper slice fills it in with the
  /// registration of the helper, which then sets `helperNeedsApproval`. Nothing registers before
  /// the person turns the switch on.
  @ObservationIgnored public var registerHelper: @MainActor () -> Void = {}
  /// What the "approve" button does. The Mac's helper slice fills it in: it opens the place where
  /// the person approves the helper.
  @ObservationIgnored public var requestHelperApproval: @MainActor () -> Void = {}

  /// The value the setting has until someone changes it, from the contract.
  nonisolated static let defaultBatteryFloorPercent: Int =
    Setting.defaultValue(for: Setting.powerBatteryFloorPercent)?.int ?? 0

  /// How many `power.changed` events were applied. A reply to `power.status` that was asked for
  /// before the latest of them is older than what the replica holds and is dropped.
  private(set) var eventsApplied: UInt64 = 0

  /// The status an event brought: the engine's newest word.
  func apply(_ status: PowerStatus) {
    eventsApplied &+= 1
    self.status = status
  }

  /// The reply to `power.status` asked for when `eventsApplied` was `askedAt`.
  func applyReply(_ status: PowerStatus, askedAt: UInt64) {
    guard eventsApplied == askedAt else { return }
    self.status = status
  }

  /// `power.keepAwake` changed (a `settings.changed`, or the engine's answer to our own change):
  /// the wish follows at once, and the state follows with the next `power.changed`.
  func applyKeepAwake(_ value: JsonValue) {
    guard case .bool(let wish) = value, var status else { return }
    status.keepAwake = wish
    self.status = status
  }

  /// A value the contract does not offer is not shown as a choice.
  func applyFloor(_ value: JsonValue) {
    guard let percent = value.int, Setting.powerBatteryFloorPercentChoices.contains(percent) else {
      return
    }
    batteryFloorPercent = percent
  }

  func beginChange(keepAwake wish: Bool) -> Bool {
    guard pendingKeepAwake == nil else { return false }
    pendingKeepAwake = wish
    return true
  }

  func endChange() {
    pendingKeepAwake = nil
  }

  /// How the replica reads for the views: the engine's state with the pending change over it.
  public func presentation(connected: Bool) -> KeepAwakePresentation {
    KeepAwakePresentation(
      status: status, floorPercent: batteryFloorPercent, pendingKeepAwake: pendingKeepAwake,
      helperNeedsApproval: helperNeedsApproval, connected: connected)
  }

  func reset() {
    status = nil
    batteryFloorPercent = Self.defaultBatteryFloorPercent
    pendingKeepAwake = nil
  }

  func cancelInFlight() {
    pendingKeepAwake = nil
  }
}
