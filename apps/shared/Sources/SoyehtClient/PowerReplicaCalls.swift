import Foundation
import SoyehtProtocol

/// What the keep-awake switch asks of the engine (contract 27). The two settings are changed with
/// `settings.set` like any setting; the engine answers the switch once the system took or let go
/// of the lock.
extension PowerReplica {
  /// Reads the state and the floor. An engine that does not know the question leaves the switch
  /// unavailable and does not fail the connection.
  func load(through client: EngineClient) async {
    do {
      let status = try await client.request(.powerStatus, .encoded(PowerStatusParams()))
        .decoded(PowerStatus.self)
      let floor = try await client.request(
        .settingsGet, .encoded(SettingsGetParams(key: Setting.powerBatteryFloorPercent))
      ).decoded(SettingsGetResult.self)
      load(status: status, floor: floor.value)
    } catch is CancellationError {
    } catch {
      clientLogger.notice(
        "power_load_failed kind=\(String(describing: type(of: error)), privacy: .public)")
    }
  }

  func apply(_ params: JsonValue) throws {
    apply(try params.decoded(PowerStatus.self))
  }

  /// Whether `event` was about one of the power settings.
  func applySettingsChanged(_ event: SettingsChangedEvent) -> Bool {
    guard event.key == Setting.powerBatteryFloorPercent else { return false }
    applyFloor(event.value)
    return true
  }

  /// Turns keeping the computer awake on or off. The switch shows the wish until the engine
  /// answers; a refusal is shown as the policy's failure text.
  @discardableResult
  public func setKeepAwake(_ wish: Bool, through client: EngineClient) async -> Bool {
    guard beginChange(keepAwake: wish) else { return false }
    defer { endChange() }
    if wish { registerHelper() }
    do {
      _ = try await client.mutation(
        .settingsSet,
        SettingsSetParams(
          key: Setting.powerKeepAwake, value: .bool(wish), idempotencyKey: UUID().uuidString)
      ).decoded(SettingsSetResult.self)
      return true
    } catch is CancellationError {
      return false
    } catch {
      client.problem = ClientPolicy.keepAwakeFailed
      return false
    }
  }

  /// Chooses the charge at which a battery stops being drained: one of the contract's choices.
  @discardableResult
  public func setBatteryFloor(_ percent: Int, through client: EngineClient) async -> Bool {
    guard Setting.powerBatteryFloorPercentChoices.contains(percent) else { return false }
    do {
      let result = try await client.mutation(
        .settingsSet,
        SettingsSetParams(
          key: Setting.powerBatteryFloorPercent, value: .integer(Int64(percent)),
          idempotencyKey: UUID().uuidString)
      ).decoded(SettingsSetResult.self)
      applyFloor(result.value)
      return true
    } catch is CancellationError {
      return false
    } catch {
      client.problem = ClientPolicy.keepAwakeFailed
      return false
    }
  }
}
