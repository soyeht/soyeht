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
  /// Whether this computer's helper for a closed lid waits for the person's approval, as the
  /// system says it after the helper was registered. The engine's own word, the state
  /// `needs_approval`, reads the same way for the views; this one is the faster of the two.
  public private(set) var helperNeedsApproval = false
  /// The Mac's registration of the helper: the Mac app gives it, and nothing registers or opens
  /// Settings without it (a test gives a fake, and iOS none).
  @ObservationIgnored public var helper: PowerHelperRegistration?
  /// Whether the helper was registered since the switch was last turned on, so that the engine
  /// saying `needs_approval` every minute does not ask the system again.
  @ObservationIgnored private var helperAsked = false

  /// The value the setting has until someone changes it, from the contract.
  nonisolated static let defaultBatteryFloorPercent: Int =
    Setting.defaultValue(for: Setting.powerBatteryFloorPercent)?.int ?? 0

  /// How many `power.changed` events were applied. A reply to `power.status` that was asked for
  /// before the latest of them is older than what the replica holds and is dropped.
  private(set) var eventsApplied: UInt64 = 0

  /// Registers the helper with the system, when the person turns the switch on and when the engine
  /// says the lid waits for the helper's approval and it was not asked since. Registering is the
  /// system's own: it shows its notice of a background item, and the person approves in System
  /// Settings, which only the person's click on the approval button opens (`requestHelperApproval`).
  public func registerHelper() {
    guard let helper else { return }
    helperAsked = true
    helperNeedsApproval = helper.register() == .requiresApproval
  }

  /// What the "approve" button does: opens the place where the person approves the helper.
  public func requestHelperApproval() {
    helper?.openApprovalSettings()
  }

  /// What the helper does with the engine's word: a wish that went off or a lid that is covered
  /// leaves nothing to approve, and the state `needs_approval` registers the helper once.
  private func helperFollows(_ status: PowerStatus) {
    guard status.keepAwake, !status.lidCovered else {
      helperAsked = false
      helperNeedsApproval = false
      return
    }
    if status.state == .needs_approval, !helperAsked { registerHelper() }
  }

  /// The status an event brought: the engine's newest word.
  func apply(_ status: PowerStatus) {
    eventsApplied &+= 1
    self.status = status
    helperFollows(status)
  }

  /// The reply to `power.status` asked for when `eventsApplied` was `askedAt`.
  func applyReply(_ status: PowerStatus, askedAt: UInt64) {
    guard eventsApplied == askedAt else { return }
    self.status = status
    helperFollows(status)
  }

  /// `power.keepAwake` changed (a `settings.changed`, or the engine's answer to our own change):
  /// the wish follows at once, and the state follows with the next `power.changed`.
  func applyKeepAwake(_ value: JsonValue) {
    guard case .bool(let wish) = value, var status else { return }
    status.keepAwake = wish
    self.status = status
    helperFollows(status)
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
    helperNeedsApproval = false
    helperAsked = false
    batteryFloorPercent = Self.defaultBatteryFloorPercent
    pendingKeepAwake = nil
  }

  func cancelInFlight() {
    pendingKeepAwake = nil
  }
}
