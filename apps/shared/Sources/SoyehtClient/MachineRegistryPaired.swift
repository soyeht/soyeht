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
    // Before the pairing: a device this computer cannot keep would be left on the other machine.
    guard !loadFailed else { throw MachineError.listUnreadable }
    let link = try PairingLink(text)
    // One engine, one route: pairing again with an engine this window already reaches would leave a
    // second device on it for nothing.
    guard !identities.holds(link.engineId, otherThan: .ssh) else {
      throw MachineError.alreadyHere(.removed)
    }
    let credential = try await session.pair(text, deviceName: deviceName)
    return try await keepPaired(credential, name: name, address: link.address, vault: vault)
  }

  /// Saves the machine that `credential` was made for. One that the person gave up on meanwhile is
  /// not kept, and its device is taken off the other computer's list.
  func keepPaired(
    _ credential: DeviceCredential, name: String, address: URL, vault: any MachineVault
  ) async throws -> MachineHandle {
    if Task.isCancelled {
      _ = await Task { @MainActor in await self.revokeUnkept(credential) }.value
      throw CancellationError()
    }
    // Again: the pairing waited for a person, and the local engine's id is unknown until it first
    // connects. The device just made is of no use here, so it is revoked.
    guard !identities.holds(credential.engineId, otherThan: .ssh) else {
      throw MachineError.alreadyHere(await revokeUnkept(credential))
    }
    let machine = SavedMachine(
      id: makeId(), name: name.isEmpty ? IncomingPairing.hostAndPort(address) : name,
      route: .paired, engineId: credential.engineId)
    let handle: MachineHandle
    do {
      try vault.save(credential, machineId: machine.id)
      guard let made = makeHandle(machine) else { throw MachineError.pairingUnavailable }
      handle = made
      try append(handle)
    } catch {
      // The machine cannot be kept, so the pairing is undone: this computer's device is revoked at
      // the machine, and the person is told if it could not be (`machineNotSaved`).
      do { try vault.forget(machineId: machine.id) } catch {
        clientLogger.error("machine_credential_unforgotten")
      }
      throw MachineError.notSaved(await revokeUnkept(credential))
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

  /// Before the app is uninstalled with its data: every paired machine is asked, all at once and
  /// for no longer than `limit` in all, to revoke this computer's device, as removing a machine
  /// asks. One that did is forgotten here; one that did not answer stays saved, and the command
  /// line names it as still listing this computer (contract 13, section 7).
  public func leavePairedMachines(
    within limit: Duration = .milliseconds(ClientPolicy.savedMachinesLeaveMs)
  ) async {
    let paired = handles.filter { $0.machine.route == .paired }
    if paired.isEmpty { return }
    let answers = await Self.answers(
      to: paired.map { handle in
        { @MainActor in (id: handle.id, removal: await self.revokeOwnDevice(of: handle)) }
      }, within: limit)
    for id in answers.filter({ $0.removal == .removed }).map(\.id) {
      do { try forget(id) } catch { clientLogger.error("machine_not_forgotten") }
    }
  }

  /// What was answered within `limit`, in the order it came, with every question asked at once. One
  /// that is still open at the limit is cancelled and not waited for.
  static func answers<Answer: Sendable>(
    to questions: [@MainActor () async -> Answer], within limit: Duration
  ) async -> [Answer] {
    let (stream, answered) = AsyncStream.makeStream(of: Answer.self)
    let asking = questions.map { question in Task { answered.yield(await question()) } }
    let deadline = Task {
      do { try await Task.sleep(for: limit) } catch { return }
      answered.finish()
    }
    var answers: [Answer] = []
    for await answer in stream {
      answers.append(answer)
      if answers.count == asking.count { break }
    }
    deadline.cancel()
    for task in asking { task.cancel() }
    return answers
  }

  /// Asks the paired machine to revoke this computer's own device. A reply is `removed`. The real
  /// engine closes the connection of a device inside `device.revoke`, so the client may see a
  /// disconnect instead of a reply: it dials again (twice at most), and a refusal of the signed `hello`
  /// (`unauthorized`) says the device was revoked. Only a real failure is `stillListed`.
  func revokeOwnDevice(of handle: MachineHandle) async -> Removal {
    // Already refused by that engine: there is nothing left to ask it.
    if handle.client.remote.deviceRevoked { return .removed }
    guard let vault else { return .stillListed }
    let saved: DeviceCredential?
    do { saved = try vault.load(machineId: handle.id) } catch {
      clientLogger.error("machine_credential_unreadable")
      return .stillListed
    }
    guard let credential = saved else { return .stillListed }
    let deadline = ContinuousClock.now + revokeWait
    if handle.client.connected {
      return await revoke(credential, through: handle.client, until: deadline)
    }
    return await revokeUnkept(credential, until: deadline)
  }

  /// Revokes the device of a pairing that was not kept: it dials with the credential for no longer
  /// than `revokeWait`, and an engine that cannot be reached leaves the device listed.
  private func revokeUnkept(
    _ credential: DeviceCredential, until limit: ContinuousClock.Instant? = nil
  ) async -> Removal {
    let deadline = limit ?? ContinuousClock.now + revokeWait
    let client = revoker(credential)
    keepApart(client)
    client.start()
    defer { client.stop() }
    while !client.connected, ContinuousClock.now < deadline {
      if client.credentialRejected { return Self.removal(after: client) }
      do { try await Task.sleep(for: .milliseconds(20)) } catch { return .stillListed }
    }
    if client.credentialRejected { return Self.removal(after: client) }
    return client.connected
      ? await revoke(credential, through: client, until: deadline) : .stillListed
  }

  /// One `device.revoke` call on `client`'s connection; returns `nil` when the connection ended
  /// without an answer or timeout, so the caller can redial to learn whether the device is gone.
  private func sendRevoke(
    _ credential: DeviceCredential, through client: EngineClient,
    until deadline: ContinuousClock.Instant
  ) async -> Removal? {
    let remaining = deadline - ContinuousClock.now
    guard remaining > .zero else { return .stillListed }
    let params = DeviceRevokeParams(
      deviceId: credential.deviceId, idempotencyKey: UUID().uuidString)
    do {
      _ = try await client.request(
        .deviceRevoke, .encoded(params), timeoutSeconds: remaining.seconds, lane: .priority)
      return .removed
    } catch ClientFailure.remote(let kind, _, _) {
      return kind == ErrorKind.unauthorized.rawValue ? .removed : .stillListed
    } catch ClientFailure.requestTimeout {
      return .stillListed
    } catch {
      return nil
    }
  }

  /// `device.revoke` for this computer's own device, answered by `client`'s connection.
  private func revoke(
    _ credential: DeviceCredential, through client: EngineClient,
    until deadline: ContinuousClock.Instant
  ) async -> Removal {
    if let outcome = await sendRevoke(credential, through: client, until: deadline) {
      return outcome
    }
    return await refusedOnRedial(credential, until: deadline)
  }

  /// The engine answers and then closes the connection, and may close it first. So the client dials
  /// again, up to `redials` times: refused as `unauthorized` means the device is gone from the
  /// engine's list; connected means the device is still listed, so `device.revoke` is sent again;
  /// an attempt that reaches the engine and gets neither is made again.
  private func refusedOnRedial(
    _ credential: DeviceCredential, until deadline: ContinuousClock.Instant
  ) async -> Removal {
    for _ in 0..<Self.redials where ContinuousClock.now < deadline {
      let redial = revoker(credential)
      keepApart(redial)
      redial.start()
      defer { redial.stop() }
      while ContinuousClock.now < deadline {
        if redial.credentialRejected { return Self.removal(after: redial) }
        if redial.connected {
          if let outcome = await sendRevoke(credential, through: redial, until: deadline) {
            return outcome
          }
          break
        }
        do { try await Task.sleep(for: .milliseconds(20)) } catch { return .stillListed }
      }
      if redial.credentialRejected { return Self.removal(after: redial) }
    }
    return .stillListed
  }

  /// Only the engine's own `unauthorized` says the device is gone: an engine that says the access
  /// is for another engine is not the one that held it.
  static func removal(after redial: EngineClient) -> Removal {
    redial.credentialRejection?.kind == ErrorKind.unauthorized.rawValue ? .removed : .stillListed
  }

  /// How many times a removal dials again after the connection ended with no answer
  /// (contract 22, section 5).
  private static let redials = 2
}

extension MachineHandle {
  /// What the person is told before a paired machine is removed: an engine that asks for the
  /// person's code refuses this computer for a day after it leaves (contract 22, section 5).
  public var removalNotes: [String] {
    machine.route == .paired && client.engineOffers(.pairing_code)
      ? [ClientPolicy.machineRemoveWaitsADay] : []
  }
}
