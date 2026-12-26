import Foundation
import SoyehtProtocol

public struct PairPrompt: Identifiable, Sendable {
  public let requestId: String
  public let deviceName: String
  public let fingerprint: String
  public let expiresAt: String?
  /// What the device says it is, when it says.
  public let deviceKind: DeviceKind?
  public var id: String { requestId }
  /// The short code to compare with the one the new device shows (ADR 0152). `nil` when the
  /// fingerprint has none: such a request cannot be compared, so it must not be allowed.
  public var comparisonCode: String? { PairingCopy.comparisonCode(fingerprint) }

  init(_ event: DevicePairRequestedEvent) {
    requestId = event.requestId
    deviceName = event.deviceName
    fingerprint = event.fingerprint
    deviceKind = event.deviceKind
    expiresAt = nil
  }
  init(_ pending: DevicePairPending) {
    requestId = pending.requestId
    deviceName = pending.deviceName
    fingerprint = pending.fingerprint
    deviceKind = pending.deviceKind
    expiresAt = pending.expiresAt
  }
}

extension EngineClient {
  /// Keeps `pairRequests` and `devices` in step with the engine's device events.
  func applyDeviceEvent(_ eventName: EventName, _ params: JsonValue) throws {
    switch eventName {
    case .devicePairRequested:
      let event = try params.decoded(DevicePairRequestedEvent.self)
      storedPairRequests.removeAll { $0.requestId == event.requestId }
      storedPairRequests.append(PairPrompt(event))
    case .devicePaired:
      let device = try params["device"].decoded(Device.self)
      storedPairRequests.removeAll { $0.fingerprint == device.fingerprint }
      devices.removeAll { $0.deviceId == device.deviceId }
      if !device.revoked { devices.append(device) }
    case .deviceRevoked: devices.removeAll { $0.deviceId == params["deviceId"].string }
    default: break
    }
  }
}
