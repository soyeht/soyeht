import Foundation
import SoyehtProtocol

/// What removing a machine left behind (contract 22, section 5).
public enum Removal: Sendable, Equatable {
  case removed
  /// A paired machine that could not be asked to revoke this computer: the device stays in that
  /// machine's list until it is revoked there.
  case stillListed

  /// What the person is told of it, when there is something to tell.
  public var text: String? { self == .stillListed ? ClientPolicy.machineRemoveStillListed : nil }
}

extension MachineRegistry {
  /// Pairs this computer with the engine that made `link` and saves it as a machine, with its one
  /// credential in the vault under the machine's id (contract 22, section 5). The person compares
  /// the code `session` shows with the one on the other computer, and allows it there.
  @discardableResult
  public func addPaired(
    name: String, link text: String, session: PairingSession, deviceName: String
  )
    async throws -> MachineHandle
  {
    guard let vault else { throw MachineError.pairingUnavailable }
    let link = try PairingLink(text)
    // One engine, one route: pairing again with an engine this window already reaches would leave a
    // second device on it for nothing.
    guard !identities.holds(link.engineId, otherThan: .ssh) else {
      throw MachineError.alreadyHere
    }
    let credential = try await session.pair(text, deviceName: deviceName)
    let machine = SavedMachine(
      id: makeId(), name: name.isEmpty ? IncomingPairing.hostAndPort(link.address) : name,
      route: .paired, engineId: credential.engineId)
    try vault.save(credential, machineId: machine.id)
    guard let handle = makeHandle(machine) else {
      try vault.forget(machineId: machine.id)
      throw MachineError.pairingUnavailable
    }
    do { try append(handle) } catch {
      try vault.forget(machineId: machine.id)
      throw error
    }
    closeSshRoutes(into: credential.engineId, except: machine.id)
    handle.client.start()
    return handle
  }

  /// An `ssh` route that reaches the engine a paired one proved is the one closed (contract 22,
  /// section 3).
  private func closeSshRoutes(into engineId: String, except id: String) {
    for other in handles where other.id != id && other.machine.engineId == engineId {
      other.client.endRoute(with: .engine(.sameEngine))
    }
  }

  /// Asks the paired machine to revoke this computer's own device. A reply is `removed`. The real
  /// engine closes the connection of a device inside `device.revoke`, so the client may see a
  /// disconnect instead of a reply: it dials once more, and a refusal of the signed `hello`
  /// (`unauthorized`) says the device was revoked. Only a real failure is `stillListed`.
  func revokeOwnDevice(of handle: MachineHandle) async -> Removal {
    guard let vault, handle.client.connected else { return .stillListed }
    let saved: DeviceCredential?
    do { saved = try vault.load(machineId: handle.id) } catch {
      clientLogger.error("machine_credential_unreadable")
      return .stillListed
    }
    guard let credential = saved else { return .stillListed }
    let probe = ReconnectBackoff.liveProbe.deadline
    let params = DeviceRevokeParams(
      deviceId: credential.deviceId, idempotencyKey: UUID().uuidString)
    do {
      _ = try await handle.client.request(
        .deviceRevoke, .encoded(params), timeoutSeconds: probe.seconds, lane: .priority)
      return .removed
    } catch ClientFailure.remote(let kind, _, _) {
      return kind == ErrorKind.unauthorized.rawValue ? .removed : .stillListed
    } catch ClientFailure.requestTimeout {
      return .stillListed
    } catch {
      return await refusedOnRedial(credential, of: handle.id, within: probe)
    }
  }

  /// One more dial with the credential: refused as `unauthorized` means the device is gone from
  /// the engine's list; answered means it is still on it.
  private func refusedOnRedial(
    _ credential: DeviceCredential, of machineId: String, within probe: Duration
  ) async -> Removal {
    let redial = EngineClient(credential: credential)
    keepApart(redial, from: machineId)
    redial.start()
    defer { redial.stop() }
    var waited = Duration.zero
    while waited < probe {
      if redial.credentialRejected { return Self.removal(after: redial) }
      if redial.connected { return .stillListed }
      do { try await Task.sleep(for: .milliseconds(20)) } catch { break }
      waited += .milliseconds(20)
    }
    return redial.credentialRejected ? Self.removal(after: redial) : .stillListed
  }

  /// Only the engine's own `unauthorized` says the device is gone: an engine that says the access
  /// is for another engine is not the one that held it.
  static func removal(after redial: EngineClient) -> Removal {
    redial.credentialRejection == ErrorKind.unauthorized.rawValue ? .removed : .stillListed
  }
}

extension MachineHandle {
  /// What the person is told before a paired machine is removed: an engine that asks for the
  /// person's code refuses this computer for a day after it leaves (contract 22, section 5).
  public var removalNotes: [String] {
    machine.route == .paired && client.engineOffers(.pairing_code)
      ? [ClientPolicy.machineRemoveWaitsADay] : []
  }
}
