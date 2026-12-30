import Foundation
import Observation
import SoyehtProtocol

@MainActor @Observable
public final class PairingSession {
  public private(set) var fingerprint = ""
  /// The short code to compare with the one the Mac shows (ADR 0152).
  public var comparisonCode: String { PairingCopy.comparisonCode(fingerprint) ?? fingerprint }
  /// The six digits a computer that cannot recognise its own app asks the person to type there
  /// (ADR 0164), while the pairing waits. None from a Mac.
  public private(set) var approvalCode: String?
  public private(set) var status = PairingCopy.connecting
  @ObservationIgnored private var wire: Wire?
  @ObservationIgnored private var earlyResult: PairResultEvent?
  @ObservationIgnored var now: () -> Date = Date.init
  @ObservationIgnored var waitForExpiry: @MainActor (Duration) async -> Bool = { duration in
    do {
      try await Task.sleep(for: duration)
      return true
    } catch { return false }
  }
  @ObservationIgnored var retryDelay: Duration = .seconds(1)
  /// What this device says it is in `pair.begin`: the engine keeps it with the device and repeats
  /// it on the approval and in the list of devices (contract 22, section 5).
  private let deviceKind: DeviceKind?

  var sentKind: String? { deviceKind?.rawValue }

  /// A device sends the kind it is, and no field when it says none or one no engine knows.
  public init(deviceKind: DeviceKind? = .thisDevice) {
    self.deviceKind = deviceKind.flatMap(PairingCopy.kindWord) == nil ? nil : deviceKind
  }
  public func cancel() {
    wire?.close()
    wire = nil
  }

  public func pair(_ text: String, deviceName: String) async throws -> DeviceCredential {
    let link = try PairingLink(text)
    let deviceName = deviceName.utf8Prefix(ProtocolLimits.deviceNameBytes)
    guard !deviceName.isEmpty else { throw ClientFailure.invalidFrame }
    let identity = PairingIdentity()
    fingerprint = identity.fingerprint
    // A link of an engine that takes the window's id gets the id and never the code.
    let codeId = link.codeId
    let begin = PairBeginParams(
      code: codeId == nil ? link.code : nil, codeId: codeId, deviceName: deviceName,
      devicePublicKey: identity.publicKey, idempotencyKey: UUID().uuidString,
      deviceKind: sentKind)
    var prove: PairProveParams?
    let deadline = now().addingTimeInterval(TimeInterval(ProtocolLimits.pairingWindowSeconds))
    let watchdog = Task { [weak self, wait = waitForExpiry] in
      if await wait(.seconds(ProtocolLimits.pairingWindowSeconds)) { self?.cancel() }
    }
    defer {
      watchdog.cancel()
      cancel()
      approvalCode = nil
    }
    for attempt in 0..<5 {
      try Task.checkCancellation()
      let wire = Wire(url: link.address)
      self.wire = wire
      earlyResult = nil
      do {
        try await wire.open()
        let first = try await wire.next()
        let greeting = try JSONDecoder().decode(JsonValue.self, from: first.payload)
        guard first.kind == 1, greeting["method"].eventName == .authChallenge,
          greeting["params"]["engineId"].string == link.engineId
        else { throw ClientFailure.invalidFrame }
        let result = try await request(.pairBegin, .encoded(begin)).decoded(PairBeginResult.self)
        // Only the engine whose key the QR named can sign this; anything else is refused before
        // the device proves that it knows the code (ADR 0132).
        guard let challenge = Data(base64Encoded: result.challenge), challenge.count == 32 else {
          throw ClientFailure.invalidFrame
        }
        try EngineVerification.verify(
          result.engineProof,
          signed: Data("soyeht-engine-pair-v1".utf8) + challenge
            + identity.key.publicKey.rawRepresentation + Data(result.requestId.utf8),
          engineKey: link.engineKey,
          missing: PairingCopy.notProven)
        if prove == nil {
          prove = PairProveParams(
            requestId: result.requestId,
            proof: try identity.proof(
              code: link.code, challenge: result.challenge, name: deviceName),
            idempotencyKey: UUID().uuidString)
        }
        guard prove?.requestId == result.requestId else { throw ClientFailure.invalidFrame }
        approvalCode = try await request(.pairProve, .encoded(prove!))
          .decoded(PairProveResult.self).approvalCode.flatMap(PairingCopy.approvalCode)
        status = PairingCopy.waitingForTheComputer
        while earlyResult == nil {
          guard now() < deadline else { throw ClientFailure.timeout }
          try Task.checkCancellation()
          let frame = try await wire.next()
          guard frame.kind == 1 else { throw ClientFailure.invalidFrame }
          let event = try JSONDecoder().decode(JsonValue.self, from: frame.payload)
          if event["method"].eventName == .pairResult {
            earlyResult = try event["params"].decoded(PairResultEvent.self)
          }
        }
        let paired = earlyResult!
        guard paired.requestId == result.requestId else { throw ClientFailure.invalidFrame }
        guard paired.approved, let token = paired.deviceToken, let device = paired.deviceId else {
          throw ClientFailure.remote(
            "pairing_refused", paired.reason ?? PairingCopy.notAllowed)
        }
        return DeviceCredential(
          engineId: link.engineId, deviceId: device, address: link.address,
          token: token, key: identity.key.rawRepresentation, engineKey: link.engineKey)
      } catch {
        wire.close()
        if Task.isCancelled { throw CancellationError() }
        if let failure = error as? ClientFailure, !failure.canRetry { throw failure }
        if now() >= deadline { throw ClientFailure.timeout }
        guard attempt < 4 else { throw error }
        status = PairingCopy.reconnecting
        try await Task.sleep(for: retryDelay)
      }
    }
    throw ClientFailure.disconnected
  }

  private func request(_ method: RequestMethod, _ params: JsonValue) async throws -> JsonValue {
    guard let wire else { throw ClientFailure.disconnected }
    let id = UUID().uuidString
    let timeout = Task { @MainActor in
      do { try await Task.sleep(for: .seconds(12)) } catch { return }
      wire.close(ClientFailure.timeout)
    }
    defer { timeout.cancel() }
    try await wire.send(
      .object([
        "jsonrpc": .string("2.0"), "id": .string(id),
        "method": .string(method.rawValue), "params": params,
      ]))
    while true {
      let frame = try await wire.next()
      guard frame.kind == 1 else { throw ClientFailure.invalidFrame }
      let message = try JSONDecoder().decode(JsonValue.self, from: frame.payload)
      guard message["jsonrpc"].string == "2.0" else { throw ClientFailure.invalidFrame }
      if message["method"].eventName == .pairResult {
        earlyResult = try message["params"].decoded(PairResultEvent.self)
      }
      guard message["id"].string == id else { continue }
      if message["error"] != .null {
        throw ClientFailure.remote(
          message["error"]["data"]["kind"].string ?? "pairing_failed",
          message["error"]["message"].string ?? "Pairing refused.")
      }
      return message["result"]
    }
  }
}
