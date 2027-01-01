import Foundation
import SoyehtProtocol

/// What the keep-awake switch asks of the engine (contract 27). The two settings are changed with
/// `settings.set` like any setting; the engine answers the switch once the system took or let go
/// of the lock.
extension PowerReplica {
  /// How long the engine may take to answer the switch: the system's call to hold or let go of the
  /// lock can be slow, and the engine ends it at `powerLockWaitSec`. The client waits that long
  /// and the margin for the engine's own failure to come back.
  static var setTimeoutSeconds: Double {
    engineDeadlineTimeout(ProtocolLimits.powerLockWaitSec)
  }

  /// Reads the state and the floor. An engine that does not know the question leaves the switch
  /// unavailable and does not fail the connection. Events are already subscribed, so the status is
  /// applied as soon as it is read, and not at all when an event came after it was asked for.
  func load(through client: EngineClient) async {
    do {
      let askedAt = eventsApplied
      let status = try await client.request(.powerStatus, .encoded(PowerStatusParams()))
        .decoded(PowerStatus.self)
      applyReply(status, askedAt: askedAt)
      let floorAskedAt = floorEventsApplied
      let floor = try await client.request(
        .settingsGet, .encoded(SettingsGetParams(key: Setting.powerBatteryFloorPercent))
      ).decoded(SettingsGetResult.self)
      applyFloorReply(floor.value, askedAt: floorAskedAt)
    } catch is CancellationError {
    } catch {
      Self.log("power_load_failed", error)
    }
  }

  func apply(_ params: JsonValue) throws {
    apply(try params.decoded(PowerStatus.self))
  }

  /// Whether `event` was about one of the power settings.
  func applySettingsChanged(_ event: SettingsChangedEvent) -> Bool {
    switch event.key {
    case Setting.powerBatteryFloorPercent: applyFloorEvent(event.value)
    case Setting.powerKeepAwake: applyKeepAwakeEvent(event.value)
    default: return false
    }
    return true
  }

  /// A failure is logged by its kind, never its message (which can carry paths).
  private static func log(_ event: String, _ error: Error) {
    let kind: String
    if case ClientFailure.remote(let remote, _, _) = error {
      kind = remote
    } else {
      kind = String(describing: type(of: error))
    }
    clientLogger.notice("\(event, privacy: .public) kind=\(kind, privacy: .public)")
  }

  /// Turns keeping the computer awake on or off. The switch shows the wish until the engine
  /// answers; a refusal is shown as the policy's failure text.
  @discardableResult
  public func setKeepAwake(_ wish: Bool, through client: EngineClient) async -> Bool {
    guard let token = beginChange(keepAwake: wish) else { return false }
    defer { endChange(token) }
    let askedAt = eventsApplied
    let keepAwakeAskedAt = keepAwakeEventsApplied
    do {
      let result = try await client.mutation(
        .settingsSet,
        SettingsSetParams(
          key: Setting.powerKeepAwake, value: .bool(wish), idempotencyKey: UUID().uuidString),
        timeoutSeconds: Self.setTimeoutSeconds
      ).decoded(SettingsSetResult.self)
      // A `power.changed` or `settings.changed` that arrived while the engine was answering
      // carries the newer word.
      if eventsApplied == askedAt, keepAwakeEventsApplied == keepAwakeAskedAt {
        applyKeepAwake(result.value)
      }
      // The engine took the wish at this computer's switch: only now the helper may be registered,
      // unless a newer `settings.changed` already turned it off.
      if result.value == .bool(true),
        keepAwakeEventsApplied == keepAwakeAskedAt || status?.keepAwake == true
      {
        armHelper()
      }
      return true
    } catch is CancellationError {
      return false
    } catch {
      fail(error, client)
      return false
    }
  }

  /// Chooses the charge at which a battery stops being drained: one of the contract's choices.
  @discardableResult
  public func setBatteryFloor(_ percent: Int, through client: EngineClient) async -> Bool {
    guard Setting.powerBatteryFloorPercentChoices.contains(percent) else { return false }
    let askedAt = beginFloorChange()
    do {
      let result = try await client.mutation(
        .settingsSet,
        SettingsSetParams(
          key: Setting.powerBatteryFloorPercent, value: .integer(Int64(percent)),
          idempotencyKey: UUID().uuidString)
      ).decoded(SettingsSetResult.self)
      applyFloorReply(result.value, askedAt: askedAt)
      return true
    } catch is CancellationError {
      return false
    } catch {
      fail(error, client)
      return false
    }
  }

  /// A refused change is shown as the policy's failure text; a connection that went away is not
  /// the engine refusing, and the switch already says nothing can be asked.
  private func fail(_ error: Error, _ client: EngineClient) {
    Self.log("power_set_failed", error)
    if case ClientFailure.disconnected = error { return }
    client.problem = ClientPolicy.keepAwakeFailed
  }
}
