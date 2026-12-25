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
    let reason = ClientFailure.requestTimeout("pair.begin")
    if !whileItReads { wire.close(reason) }
    let reader = Task { try await wire.next() }
    if whileItReads {
      // Gives the read the time to reach the socket. Not a margin: a read that has not reached it
      // is the other case, which has the same answer.
      try await Task.sleep(for: .milliseconds(200))
      wire.close(reason)
    }
    do {
      _ = try await reader.value
      Issue.record("A closed wire produced a frame")
    } catch ClientFailure.requestTimeout(let method) {
      #expect(method == "pair.begin")
    } catch {
      Issue.record("Expected the close reason, got \(error.localizedDescription)")
    }
  }
#endif
