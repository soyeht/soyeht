#if os(macOS)
  import Foundation
  import SoyehtProtocol
  import Testing

  @testable import SoyehtClient

  /// How many times the engine's log says it began `method`.
  private func engineStarts(of method: String, in log: String) -> Int {
    log.split(separator: "\n").filter {
      $0.contains("\"engine.operation_started\"") && $0.contains("\"method\":\"\(method)\"")
    }.count
  }

  /// What the shown terminal has printed so far.
  @MainActor private final class Screen {
    var text = ""
  }

  /// Keys and a request, with the main actor busy for longer than the request's deadline: both
  /// reach the engine meanwhile and the request is answered, not timed out. The deadline is a few
  /// times what the engine takes to answer an idle client (a second at least), so a loaded host
  /// that makes the engine slow does not make it the engine's fault, and the stall is longer than
  /// that deadline whatever it is.
  @MainActor private func keysAndARequestWhileBusy(
    _ client: EngineClient, _ fixture: EngineFixture, _ screen: Screen
  ) async throws {
    let asked = ContinuousClock.now
    _ = try await client.request(.usageList, .encoded(UsageListParams()))
    let (seconds, attoseconds) = asked.duration(to: .now).components
    let deadline = max(1, 3 * (Double(seconds) + Double(attoseconds) / 1e18)).rounded(.up)
    let revision = client.connectionRevision
    let (inputs, usages) = (
      engineStarts(of: RequestMethod.paneInput.rawValue, in: fixture.logText),
      engineStarts(of: RequestMethod.usageList.rawValue, in: fixture.logText)
    )
    let usage = Task {
      try await client.request(.usageList, .encoded(UsageListParams()), timeoutSeconds: deadline)
    }
    for key in "printf 'KEYS_%s' DONE; echo\r".utf8 { client.input(Data([key])) }
    await keepMainActorBusy(
      for: deadline * 1.5,
      until: {
        let log = fixture.logText
        return engineStarts(of: RequestMethod.paneInput.rawValue, in: log) > inputs
          && engineStarts(of: RequestMethod.usageList.rawValue, in: log) > usages
      }, cap: 120)
    _ = try await usage.value
    #expect(client.connected)
    #expect(client.connectionRevision == revision)
    try await until(seconds: 90) { screen.text.contains("KEYS_DONE") }
  }

  /// A backlog over its limit ends the connection, says why, and the next connection starts again
  /// from the engine's state.
  @MainActor private func aBacklogOverItsLimitEndsTheConnectionAndSaysWhy(
    _ client: EngineClient
  ) async throws {
    try await until(seconds: 90) { client.connected }
    client.incomingQueueBytes = 256 * 1024
    client.stop()
    client.start()
    try await until(seconds: 90) { client.connected }
    let before = client.connectionRevision
    client.input(Data("head -c 3000000 /dev/urandom | base64\r".utf8))
    let resynchronize = ClientFailure.invalidStream.localizedDescription
    // The backlog is what the engine sends while the main actor is held: the stalls grow until one
    // is longer than what a host this slow needs to send more than the limit.
    await keepMainActorBusy(
      until: { client.connectionText == resynchronize }, cap: 240, longestSlice: 4)
    #expect(client.connectionText == resynchronize)
    #expect(!client.connected)
    client.incomingQueueBytes = ClientPolicy.capsIncomingQueueBytes
    try await until(seconds: 90) { client.connected && client.connectionRevision > before }
  }

  /// The whole client against the engine programs of the build, with the main actor busy: a
  /// request whose deadline passes meanwhile is answered and the connection stays, the keys typed
  /// meanwhile reach the engine, and a backlog over its limit ends the connection and says why.
  /// One engine and one client for all of it. No result here is a time: a wait ends when what it
  /// waits for has happened. (The order of answers and frames is `ApplyOrder`'s, the order of
  /// requests on the wire `BusyMainActor`'s.)
  extension BusyMainActor {
    @Test func theClientKeepsItsConnectionAndItsKeysMovingWhileTheMainActorIsBusy() async throws {
      guard let fixture = EngineFixture() else { return }
      let client = EngineClient(socket: fixture.socketPath)
      defer { fixture.tearDown(client) }
      try await fixture.start()
      client.start()
      try await until(seconds: 90) { client.connected }
      let screen = Screen()
      client.terminalOutput = { bytes, reset in
        if reset { screen.text = "" }
        screen.text += String(decoding: bytes, as: UTF8.self)
      }
      _ = try await client.createTerminalPane(directory: fixture.directory.path)
      try await until(seconds: 90) { screen.text.contains("SWIFT_READY>") }
      try await keysAndARequestWhileBusy(client, fixture, screen)
      try await aBacklogOverItsLimitEndsTheConnectionAndSaysWhy(client)
    }
  }
#endif
