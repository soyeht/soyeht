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
  /// system says it. The engine's own word, the state `needs_approval`, reads the same way for the
  /// views; this one is the faster of the two.
  public private(set) var helperNeedsApproval = false
  /// The Mac's registration of the helper: the Mac app gives it, and nothing registers or opens
  /// Settings without it (a test gives a fake, and iOS none).
  @ObservationIgnored public var helper: PowerHelperRegistration?
  /// The person turned the switch on at this computer and the engine took the wish: the one
  /// action of the person's that lets the engine's `needs_approval` register the helper. A wish
  /// that was already on (set from the phone or the command line) does not arm it.
  @ObservationIgnored private var helperArmed = false
  /// Whether the registration was asked since the switch was armed, so that a `needs_approval`
  /// that comes again (a reply to `power.status`, or the state back after a change) does not ask
  /// the system again, and a refusal is not retried.
  @ObservationIgnored private var helperAsked = false
  /// Bumped when the wish goes off, the lid is covered or the replica resets: the answer of the
  /// system for an older generation is dropped.
  @ObservationIgnored private var helperGeneration = 0
  /// Whether a call to the system for `needs_approval` is out.
  @ObservationIgnored private var helperBusy = false
  /// The latest call to the system, which a test awaits. The calls leave the main actor: the
  /// system's service management can take a while to answer.
  @ObservationIgnored private(set) var helperWork: Task<Void, Never>?

  /// The value the setting has until someone changes it, from the contract.
  nonisolated static let defaultBatteryFloorPercent: Int =
    Setting.defaultValue(for: Setting.powerBatteryFloorPercent)?.int ?? 0

  /// How many `power.changed` events were applied. A reply to `power.status` that was asked for
  /// before the latest of them is older than what the replica holds and is dropped.
  private(set) var eventsApplied: UInt64 = 0
  /// How many battery-floor events or newer choices have occurred. A reply asked for before the
  /// latest of them is older than what the replica holds and is dropped.
  private(set) var floorEventsApplied: UInt64 = 0
  /// How many `power.keepAwake` setting events have occurred. A reply to `settings.set` asked for
  /// before the latest of them is older than what the replica holds and is dropped.
  private(set) var keepAwakeEventsApplied: UInt64 = 0
  @ObservationIgnored private var changeToken: UInt64 = 0

  /// What the "approve" button does, from the person's click: registers the helper when the
  /// system does not know it yet (the system shows its notice of a background item), then opens
  /// the place where the person approves it, System Settings at Login Items.
  public func requestHelperApproval() {
    guard let helper else { return }
    let generation = helperGeneration
    helperWork = Task { [weak self] in
      let known = await Task.detached(priority: .utility) { helper.register() }.value
      // The wish went off, or the lid was covered, while the system registered: nothing to open.
      guard let self, generation == self.helperGeneration, self.status?.keepAwake == true else {
        return
      }
      self.helperStands(known, generation: generation)
      helper.openApprovalSettings()
    }
  }

  /// The wish is on and the engine took it from this computer's switch: from now on the engine
  /// saying the lid waits for the helper registers it, once.
  func armHelper() {
    helperArmed = true
    if let status { helperFollows(status) }
  }

  private func helperStands(_ known: PowerHelperStatus, generation: Int) {
    guard generation == helperGeneration, status?.keepAwake == true else { return }
    helperNeedsApproval = known == .requiresApproval
  }

  private func forgetHelper() {
    helperArmed = false
    helperAsked = false
    helperNeedsApproval = false
    helperBusy = false
    helperGeneration &+= 1
  }

  /// What the helper does with the engine's word. A wish that went off or a lid that is covered
  /// leaves nothing to approve, except that a status older than the switch the person is turning
  /// on does not say so. The engine knows whether there is a lid: only its `needs_approval` makes
  /// the helper matter, and then the helper is registered when the person armed it with the
  /// switch, and otherwise only read, so that nothing registers without a person's action here.
  private func helperFollows(_ status: PowerStatus) {
    guard status.keepAwake, !status.lidCovered else {
      // A status that says the wish is off may be older than the switch the person is turning
      // on. One that says the lid is covered is newer than any wish (the engine's `power.changed`
      // comes before the reply to `settings.set`): nothing is left to approve.
      if status.keepAwake || pendingKeepAwake != true { forgetHelper() }
      return
    }
    guard status.state == .needs_approval, let helper, !helperBusy else { return }
    let register = helperArmed && !helperAsked
    if register { helperAsked = true }
    helperBusy = true
    let generation = helperGeneration
    helperWork = Task { [weak self] in
      let known = await Task.detached(priority: .utility) {
        register ? helper.register() : helper.status
      }.value
      guard let self, generation == self.helperGeneration else { return }
      self.helperBusy = false
      self.helperStands(known, generation: generation)
      // The switch was armed while the system was read (`needs_approval` came before the engine's
      // reply to the wish), and the engine says nothing again until it changes: look again now.
      if self.helperArmed, !self.helperAsked, let status = self.status {
        self.helperFollows(status)
      }
    }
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

  /// The wish a `settings.changed` event brought: the engine's newest word.
  func applyKeepAwakeEvent(_ value: JsonValue) {
    guard case .bool = value else { return }
    keepAwakeEventsApplied &+= 1
    applyKeepAwake(value)
  }

  /// A value the contract does not offer is not shown as a choice.
  func applyFloor(_ value: JsonValue) {
    guard let percent = value.int, Setting.powerBatteryFloorPercentChoices.contains(percent) else {
      return
    }
    batteryFloorPercent = percent
  }

  /// The floor an event brought: the engine's newest word.
  func applyFloorEvent(_ value: JsonValue) {
    guard let percent = value.int, Setting.powerBatteryFloorPercentChoices.contains(percent) else {
      return
    }
    floorEventsApplied &+= 1
    batteryFloorPercent = percent
  }

  /// Marks a newer floor choice so an older in-flight reply cannot overwrite it.
  func beginFloorChange() -> UInt64 {
    floorEventsApplied &+= 1
    return floorEventsApplied
  }

  /// A reply to `settings.get` or `settings.set` for the battery floor asked for at `askedAt`.
  func applyFloorReply(_ value: JsonValue, askedAt: UInt64) {
    guard floorEventsApplied == askedAt else { return }
    applyFloor(value)
  }

  func beginChange(keepAwake wish: Bool) -> UInt64? {
    guard pendingKeepAwake == nil else { return nil }
    pendingKeepAwake = wish
    changeToken &+= 1
    return changeToken
  }

  func endChange(_ token: UInt64) {
    if token == changeToken { pendingKeepAwake = nil }
  }

  /// How the replica reads for the views: the engine's state with the pending change over it.
  public func presentation(connected: Bool) -> KeepAwakePresentation {
    KeepAwakePresentation(
      status: status, floorPercent: batteryFloorPercent, pendingKeepAwake: pendingKeepAwake,
      helperNeedsApproval: helperNeedsApproval, connected: connected)
  }

  func reset() {
    status = nil
    forgetHelper()
    batteryFloorPercent = Self.defaultBatteryFloorPercent
    pendingKeepAwake = nil
    changeToken &+= 1
    eventsApplied &+= 1
    floorEventsApplied &+= 1
    keepAwakeEventsApplied &+= 1
  }

  func cancelInFlight() {
    pendingKeepAwake = nil
    changeToken &+= 1
  }
}
