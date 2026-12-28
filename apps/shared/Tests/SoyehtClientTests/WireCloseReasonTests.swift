#if os(macOS)
  import SoyehtProtocol
  import Testing

  @testable import SoyehtClient

  /// The reason a wire on the local socket is closed for is what its reader is told, whether the
  /// read was already waiting or starts after the close.
  @MainActor
  @Test(arguments: [false, true])
  func aClosedLocalWireTellsItsReaderWhy(whileItReads: Bool) async throws {
    let server = try FakeEngineServer()
    defer { server.stop() }
    let wire = try await server.openedWire()
    defer { wire.close() }
    try await expectTheCloseReason(of: wire, whileItReads: whileItReads)
  }

  @Test func outgoingFrameOverLimitThrowsOutgoingLimitWithoutRetry() {
    let big = String(repeating: "x", count: ProtocolLimits.jsonBytes)
    let payload = WirePayload(message: .object(["text": .string(big)]), attachments: [])
    #expect {
      try payload.frames()
    } throws: { error in
      guard case ClientFailure.outgoingLimit(let message) = error else { return false }
      return message == "This is too large to send."
    }
    let failure = ClientFailure.outgoingLimit("Too big")
    #expect(!failure.canRetry && !failure.isTransient)
  }
#endif
