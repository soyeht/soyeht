#if os(macOS)
  import Foundation
  import SoyehtProtocol
  import Testing

  @testable import SoyehtClient

  @MainActor @Suite struct SSHRouteClient {
    private let target = SSHTarget(parsing: "ana@gpu-box")!

    private func reason(of failure: any Error) -> RouteEndReason? {
      if case ClientFailure.route(let reason, _) = failure { reason } else { nil }
    }

    private func openFailure(_ pipe: ScriptedPipe, greetingWait: Duration? = nil) async -> (
      RouteEndReason?, [[String]]
    ) {
      let launcher = ScriptedLauncher([{ pipe }])
      let transport = SSHRouteTransport(
        target: target, launcher: launcher,
        greetingWait: greetingWait ?? .milliseconds(ClientPolicy.bridgeGreetingMs))
      do { try await transport.open() } catch { return (reason(of: error), launcher.launches) }
      return (nil, launcher.launches)
    }

    @Test func aRouteThatCannotBeMadeEndsWithTheReasonOfWhatItSaid() async throws {
      let denied = ScriptedPipe(
        standardError: "ana@gpu-box: Permission denied (publickey).", status: 255)
      let (reason, launches) = await openFailure(denied)
      #expect(reason == .needsLogin)
      #expect(launches == [target.arguments])
      let later = ScriptedPipe(output: [Data("soyeht-connect 2\n".utf8)], ends: false)
      #expect(await openFailure(later).0 == .version)
      let noise = ScriptedPipe(
        output: [Data(String(repeating: "x", count: 65537).utf8)], ends: false)
      #expect(await openFailure(noise).0 == .notSoyeht)
      let silent = ScriptedPipe(ends: false)
      #expect(await openFailure(silent, greetingWait: .milliseconds(50)).0 == .unreachable)
      let missing = ScriptedLauncher([{ throw ClientFailure.disconnected }])
      let transport = SSHRouteTransport(target: target, launcher: missing)
      await #expect(throws: ClientFailure.self) { try await transport.open() }
    }

    @Test func theBytesAfterTheGreetingAreTheFramesAndTheirEndIsALostLine() async throws {
      let pipe = ScriptedPipe(output: [Greeting.line + Data("AB".utf8), Data("CD".utf8)])
      let transport = SSHRouteTransport(target: target, launcher: ScriptedLauncher([{ pipe }]))
      try await transport.open()
      #expect(try await transport.read() == Data("AB".utf8))
      #expect(try await transport.read() == Data("CD".utf8))
      await #expect(throws: ClientFailure.self) { try await transport.read() }
      try await transport.write(Data("hi".utf8))
      #expect(pipe.written == Data("hi".utf8))
    }

    private func client(
      _ pipe: @escaping @Sendable () -> ScriptedPipe, verdict: EngineAdmission? = nil
    ) -> (EngineClient, ScriptedLauncher) {
      let launcher = ScriptedLauncher([pipe])
      let client = EngineClient(ssh: target, launcher: launcher)
      if let verdict { client.identityGate = { _ in verdict } }
      return (client, launcher)
    }

    @Test func anEngineIdThatCannotBeUsedIsNotAnsweredAndWaitsForThePerson() async throws {
      for (verdict, expected) in [
        (EngineAdmission.changed, ClientPolicy.machineEngineChanged),
        (.sameEngine, ClientPolicy.machineSameEngine),
      ] {
        let pipe = ScriptedPipe(
          output: [Greeting.line + (try Greeting.challenge(engineId: "e2"))], ends: false)
        let (client, launcher) = client({ pipe }, verdict: verdict)
        client.start()
        #expect(await settles(within: 3000) { client.routeProblem != nil })
        #expect(client.connectionText == expected)
        // Nothing but the handshake: not even the `hello`.
        #expect(pipe.written.isEmpty)
        let loop = try #require(client.lifecycle)
        #expect(await loopEnds(loop))
        #expect(launcher.launches.count == 1)
        client.stop()
      }
    }

    @Test func aReasonThatNeedsThePersonIsNotDialledAgainUntilTheyTryAgain() async throws {
      let (client, launcher) = client({
        ScriptedPipe(standardError: "Host key verification failed.", status: 255)
      })
      client.start()
      #expect(await settles(within: 3000) { client.routeProblem != nil })
      let loop = try #require(client.lifecycle)
      #expect(await loopEnds(loop))
      #expect(launcher.launches.count == 1)
      #expect(client.connectionText == ClientPolicy.machineHostKey)
      client.retry()
      #expect(await settles(within: 3000) { launcher.launches.count == 2 })
      client.stop()
    }

    @Test func aHeldRouteIsDialledByTryAgainAloneAndByOneLoop() async throws {
      let (client, launcher) = client({
        ScriptedPipe(standardError: "ana@gpu-box: Permission denied (publickey).", status: 255)
      })
      client.start()
      #expect(await settles(within: 3000) { client.routeProblem != nil })
      // Stopping and starting a held route makes no loop that could dial it, and it stays held.
      client.stop()
      client.start()
      #expect(client.lifecycle == nil)
      #expect(launcher.launches.count == 1)
      #expect(client.routeProblem != nil)
      client.retry()
      #expect(await settles(within: 3000) { launcher.launches.count == 2 })
      #expect(await settles(within: 3000) { client.routeProblem != nil })
      let loop = try #require(client.lifecycle)
      #expect(await loopEnds(loop))
      #expect(launcher.launches.count == 2)
      client.stop()
    }

    @Test func aRouteTheGateRefusesIsEndedAndNothingIsLeftRunning() async throws {
      let pipe = ScriptedPipe(
        output: [Greeting.line + (try Greeting.challenge(engineId: "e2"))], ends: false)
      let (client, _) = client({ pipe }, verdict: .changed)
      client.start()
      #expect(await settles(within: 3000) { client.routeProblem != nil })
      #expect(await settles(within: 1000) { pipe.terminations >= 1 })
      client.stop()
    }

    @Test func aClientStoppedWhileItDialsSendsNothingAndLeavesNothingRunning() async throws {
      let pipe = ScriptedPipe(ends: false)
      let (client, launcher) = client({ pipe })
      client.start()
      #expect(await settles(within: 3000) { launcher.launches.count == 1 })
      let loop = try #require(client.lifecycle)
      client.stop()
      #expect(await settles(within: 1000) { pipe.terminations >= 1 })
      // The greeting arrives after the stop: nothing answers it.
      pipe.push(Greeting.line + (try Greeting.challenge(engineId: "e1")))
      #expect(await loopEnds(loop))
      #expect(pipe.written.isEmpty)
      #expect(!client.connected && launcher.launches.count == 1)
    }

    @Test func aHelloOfAnotherVersionEndsTheRouteAndWaitsForThePerson() async throws {
      let pipe = ScriptedPipe(
        output: [Greeting.line + (try Greeting.challenge(engineId: "e1"))], ends: false)
      let (client, launcher) = client({ pipe })
      client.start()
      #expect(await settles(within: 3000) { !pipe.written.isEmpty })
      let hello = try #require(try Greeting.messages(in: pipe.written).first)
      #expect(hello["method"].string == RequestMethod.hello.rawValue)
      let refusal = JsonValue.object([
        "jsonrpc": .string("2.0"), "id": hello["id"],
        "error": .object([
          "code": .integer(-32000), "message": .string("later"),
          "data": .object(["kind": .string(ErrorKind.protocol_version_unsupported.rawValue)]),
        ]),
      ])
      pipe.push(try Frame(kind: FrameKind.json, payload: JSONEncoder().encode(refusal)).encode())
      #expect(await settles(within: 3000) { client.routeProblem != nil })
      #expect(client.connectionText.hasPrefix(ClientPolicy.machineVersion))
      if case .route(.version, _)? = client.routeProblem {
      } else {
        Issue.record("not held as version")
      }
      let loop = try #require(client.lifecycle)
      #expect(await loopEnds(loop))
      #expect(launcher.launches.count == 1)
      client.stop()
    }

    @Test func aLostLineIsDialledAgainByTheTimerAndAtOnceWhenTheSystemWakes() async throws {
      let clock = HandClock()
      let (client, launcher) = client({ ScriptedPipe(status: 255) })
      client.wake.clock = clock.rest
      defer { client.stop() }
      client.start()
      #expect(await onlyDials(1, launcher, clock))
      // The time is held: there is no dial until the whole wait has passed, then the timer's.
      clock.pass(ReconnectBackoff.first - .milliseconds(1))
      #expect(await onlyDials(1, launcher, clock))
      clock.pass(.milliseconds(1))
      #expect(await onlyDials(2, launcher, clock))
      // No time passes from here on: only the wake can dial.
      client.systemWoke()
      #expect(await onlyDials(3, launcher, clock))
      #expect(client.routeProblem == nil)
    }

    @Test func onTheSshRouteNoWebHostIsOfferedAndAWebCommandIsRefused() async throws {
      let command = JsonValue.object([
        "jsonrpc": .string("2.0"), "id": .string("w1"),
        "method": .string(RequestMethod.webCommand.rawValue),
        "params": try .encoded(
          WebCommandParams(
            paneId: "p1", command: .snapshot, args: .object([:]), timeoutMs: 1000,
            operationKey: "o1")),
      ])
      let pipe = ScriptedPipe(
        output: [Greeting.line + (try Greeting.challenge(engineId: "e2"))], ends: false)
      let (client, _) = client({ pipe })
      client.start()
      #expect(await settles(within: 3000) { !pipe.written.isEmpty })
      pipe.push(try Frame(kind: FrameKind.json, payload: JSONEncoder().encode(command)).encode())
      #expect(await settles(within: 3000) { (try? Greeting.messages(in: pipe.written).count) == 2 })
      let sent = try Greeting.messages(in: pipe.written)
      try #require(sent.count == 2)
      #expect(sent[0]["method"].string == RequestMethod.hello.rawValue)
      #expect(sent[0]["params"]["capabilities"] == .null)
      #expect(sent[1]["id"].string == "w1")
      #expect(sent[1]["error"]["data"]["kind"].string == ErrorKind.internal_error.rawValue)
      #expect(sent[1]["error"]["message"].string == ClientPolicy.machineNoWebPane)
      client.stop()
    }

    @Test func onlyTheLocalRouteOffersTheWebHostAndLinksFilesOfThisComputer() {
      let host = WebHostStub()
      let local = EngineClient(socket: "", webHost: host)
      #expect(local.helloParams.capabilities == [.web_host])
      #expect(local.route == .local && local.sharesHostFiles)
      let remote = EngineClient(ssh: target, launcher: ScriptedLauncher([{ ScriptedPipe() }]))
      #expect(remote.helloParams.capabilities == nil)
      #expect(remote.route == .ssh && !remote.sharesHostFiles)
    }
  }

  @MainActor private final class WebHostStub: WebHostPort {
    func execute(_ command: WebCommandParams) async throws -> WebHostOutput {
      throw ClientFailure.disconnected
    }
  }
#endif
