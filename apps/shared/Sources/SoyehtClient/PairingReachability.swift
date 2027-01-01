import Foundation
import SoyehtProtocol

extension EngineReachability {
  /// What the Mac and the phone show when paired devices cannot reach the engine.
  public var problemText: String? {
    guard !remote else { return nil }
    let detail =
      switch reason {
      case .tailnet_address_not_found, nil: "Tailscale address not found"
      case .tailnet_lookup_failed: "the network interfaces could not be read"
      case .tailnet_listen_failed: "Soyeht could not listen on the Tailscale address"
      case .tailnet_port_in_use:
        "another program on the computer is using the port Soyeht listens on; Soyeht connects by itself once the port is free"
      case .loopback_only: "the computer listens on loopback only"
      case .unknown: "the reason is not known to this version of Soyeht"
      }
    return "Not reachable from your devices: \(detail)"
  }
}

extension PairingLink {
  /// A loopback link only works on the Mac itself: the engine had no tailnet address
  /// when the code was made.
  public var reachability: EngineReachability {
    let host = address.host?.trimmingCharacters(in: CharacterSet(charactersIn: "[]")) ?? ""
    let loopback = host.hasPrefix("127.") || host == "::1"
    return EngineReachability(
      remote: !loopback, reason: loopback ? .tailnet_address_not_found : nil)
  }
}

/// What the pairing sheet shows where the code goes.
public enum PairingSheetCode: Equatable {
  /// The window was asked for.
  case waiting
  case code
  /// The engine opened no window: the sheet says why, and neither waits nor asks for a scan.
  case failed
}

extension EngineClient {
  public var pairingSheetCode: PairingSheetCode {
    if pairCode != nil { return .code }
    return pairingStart.notice == nil ? .waiting : .failed
  }

  /// The pairing sheet's instruction, or why paired devices cannot reach this Mac.
  public var pairingGuidance: (text: String, isProblem: Bool) {
    if let problem = reachability?.problemText { return (problem, true) }
    return (PairingCopy.scanInstruction, false)
  }

  /// Asks for a pairing window. A later call supersedes this one, whose answer is then dropped, and
  /// so is a code that comes after the sheet closed.
  /// The task ends once the answer was applied or dropped.
  @discardableResult
  public func beginPairing() -> Task<Void, Never> {
    pairingStarts += 1
    let (start, showing) = (pairingStarts, pairingClosings)
    awaitedPairingStart = start
    dropPairCode()
    pairCodeExpired = false
    return pairingStart.run(in: self, saying: ClientPolicy.pairingUnavailable) {
      defer { if self.awaitedPairingStart == start { self.awaitedPairingStart = nil } }
      do {
        let code = try await self.mutation(
          .devicePairStart,
          DevicePairStartParams(idempotencyKey: UUID().uuidString)
        ).decoded(DevicePairStartResult.self)
        guard start == self.pairingStarts, showing == self.pairingClosings else { return }
        self.pairCode = code
        if let reachability = code.reachability { self.reachability = reachability }
        self.schedulePairCodeExpiry()
      } catch {
        if start == self.pairingStarts { throw error }
      }
    }
  }
  /// `sheet` is the failure of the sheet the person asked from; without one the window says it.
  public func revokeDevice(_ id: String, from sheet: SheetFailure? = nil) {
    pairingCall(from: sheet) {
      _ = try await self.mutation(
        .deviceRevoke, DeviceRevokeParams(deviceId: id, idempotencyKey: UUID().uuidString))
    }
  }
  /// The pairing sheet is closing: a call that fails from here on is the window's to say.
  public func closePairingSheet() {
    pairingClosings += 1
    awaitedPairingStart = nil
    pairCodeExpiry?.cancel()
    pairCodeExpiry = nil
    pairCodeExpired = false
    pairingStart.close()
    pairingFailure.close()
  }

  /// The pairing sheet closed: its code and what it said go.
  public func clearPairCode() {
    pairCode = nil
    closePairingSheet()
  }
  public func decidePairing(
    _ request: PairPrompt, approve: Bool, from sheet: SheetFailure? = nil
  ) {
    guard decidingPairRequests.insert(request.requestId).inserted else { return }
    let start = pairingStarts
    pairingCall(from: sheet) {
      defer { self.decidingPairRequests.remove(request.requestId) }
      _ = try await self.mutation(
        .devicePairDecide,
        DevicePairDecideParams(
          requestId: request.requestId, approve: approve, idempotencyKey: UUID().uuidString))
      self.storedPairRequests.removeAll { $0.requestId == request.requestId }
      // A code asked for in the meantime is another window's, and without one nothing ended.
      if approve, start == self.pairingStarts, self.pairCodeExpiry != nil { self.expirePairCode() }
    }
  }

  func expirePairCode() {
    dropPairCode()
    pairCodeExpired = true
    pairingStart.show(SheetNotice(message: PairingCopy.codeExpired))
  }

  private func dropPairCode() {
    pairCodeExpiry?.cancel()
    pairCodeExpiry = nil
    pairCode = nil
  }

  /// The engine closes the window by its own clock, which may differ from this computer's: the time
  /// is counted from the answer, not read from its `expiresAt`.
  private func schedulePairCodeExpiry() {
    pairCodeExpiry = Task { [weak self, wait = waitForPairingExpiry] in
      if await wait(.seconds(ProtocolLimits.pairingWindowSeconds)) { self?.expirePairCode() }
    }
  }

  private func pairingCall(
    from sheet: SheetFailure?, _ call: @escaping @MainActor () async throws -> Void
  ) {
    if let sheet { sheet.run(in: self, call) } else { perform(call) }
  }

  func applyReachability(_ params: JsonValue) throws {
    let reachability = try params.decoded(EngineReachability.self)
    self.reachability = reachability
    // A code on screen carries the address the engine had when it was made; replace it when the
    // engine becomes reachable or its address changes. So does a code still on its way.
    if reachability.remote, pairCode != nil || awaitedPairingStart != nil { beginPairing() }
  }
}
