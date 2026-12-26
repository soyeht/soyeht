import Foundation
import SoyehtProtocol

extension EngineClient {
  /// Questions still waiting for a person, across every agent pane.
  public var openRequestIds: Set<String> { agentPanes.openRequestIds }

  /// Waits for the handshake and snapshot, for work started before the app is on screen,
  /// such as a notification action.
  public func waitUntilConnected(timeout: Duration = .seconds(20)) async throws {
    let deadline = ContinuousClock.now + timeout
    while !connected {
      guard ContinuousClock.now < deadline else { throw ClientFailure.timeout }
      try await Task.sleep(for: .milliseconds(100))
    }
  }

  /// What the engine's `welcome` says about this connection: who this client is, and what the
  /// engine offers.
  func recordWelcome(_ welcome: Welcome, client: String, deviceId: String?) {
    connectionActor = Actor(role: welcome.role, client: client, deviceId: deviceId)
    engineCapabilities = Set(welcome.capabilities)
    lastOffered = engineCapabilities
    // An access that is accepted is no longer a refused one: a later lost line is only that.
    credentialRejection = nil
    machineName = welcome.machine.flatMap { Self.shown($0.name) }
    if remote.isRemote {
      remote.user = welcome.machine?.user.flatMap(Self.shown)
      remote.system = welcome.machine?.system
      // A good connection ends whatever the last failed one said.
      remote.lastEnd = nil
    }
  }

  /// A name the engine sent, as it may be shown: a remote engine is not the client's own, so
  /// control characters and characters that hide text are dropped again here (contract 22,
  /// section 6), and it is held to the bound the engine holds it to.
  static func shown(_ text: String) -> String? {
    var kept = String.UnicodeScalarView()
    for scalar in text.unicodeScalars {
      switch scalar.properties.generalCategory {
      case .control, .format, .lineSeparator, .paragraphSeparator, .privateUse, .unassigned:
        continue
      default: kept.append(scalar)
      }
    }
    var name = String(kept).trimmingCharacters(in: .whitespaces)
    while name.utf8.count > ProtocolLimits.deviceNameBytes { name.removeLast() }
    return name.isEmpty ? nil : name
  }

  /// Whether the engine of the last `welcome` offers `capability`. A phone asks for notification permission
  /// only when the engine offers `push`: without it no alert can reach the phone.
  public func engineOffers(_ capability: EngineCapability) -> Bool {
    engineCapabilities.contains(capability.rawValue)
  }

  /// Registers this device's APNs token; registering again replaces it. An engine that does not
  /// offer `push` is not asked: it would refuse (`push_unavailable`) and keep nothing.
  public func registerPush(token: String, environment: PushEnvironment) async throws {
    guard engineOffers(.push) else {
      throw ClientFailure.remote(
        ErrorKind.push_unavailable.rawValue, "This engine does not send push notifications")
    }
    _ = try await mutation(
      .pushRegister,
      PushRegisterParams(
        platform: .apns, token: token, environment: environment,
        idempotencyKey: UUID().uuidString))
  }

  public func unregisterPush() async throws {
    _ = try await mutation(
      .pushUnregister, PushUnregisterParams(idempotencyKey: UUID().uuidString))
  }

  /// The one answer path for the pane, notification actions and the Mac alike.
  public func answerPermission(paneId: String, requestId: String, optionId: String) async throws {
    try await waitUntilConnected()
    _ = try await mutation(
      .panePermissionAnswer,
      PanePermissionAnswerParams(
        paneId: paneId, requestId: requestId, optionId: optionId,
        idempotencyKey: UUID().uuidString))
  }
}
