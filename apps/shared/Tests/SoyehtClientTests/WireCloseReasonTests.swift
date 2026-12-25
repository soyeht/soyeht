#if os(macOS)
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
#endif
