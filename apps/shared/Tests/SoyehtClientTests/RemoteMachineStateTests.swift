import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// A saved access to a paired machine, for the tests that need one.
func savedAccess(
  engineId: String = "engine", deviceId: String = "device", token: String = "token",
  address: String = "ws://100.64.0.1:8291"
) throws -> DeviceCredential {
  DeviceCredential(
    engineId: engineId, deviceId: deviceId, address: try #require(URL(string: address)),
    token: token, key: Data(repeating: 1, count: 32), engineKey: Data(repeating: 2, count: 32))
}

@MainActor @Suite struct RemoteMachineRules {
  private func machine(_ id: String = "m1") -> EngineClient {
    let client = EngineClient(socket: "")
    client.remote = RemoteMachineState(scope: id)
    return client
  }

  private func pairedMachine(endedBy error: ClientFailure) throws -> EngineClient {
    let client = EngineClient(credential: try savedAccess())
    client.remote = RemoteMachineState(scope: "m1")
    #expect(client.stopsRetrying(after: client.routeFailure(error)))
    return client
  }

  @Test func onlyTheEnginesOwnRefusalSaysThisComputersDeviceIsGone() throws {
    let refused = try pairedMachine(
      endedBy: .remote(ErrorKind.unauthorized.rawValue, "not authorized"))
    #expect(refused.remote.deviceRevoked)
    // A saved access that cannot check the engine is shown as revoked too, and proves nothing.
    let unchecked = try pairedMachine(endedBy: .remote(ClientFailure.pairAgain, "pair again"))
    #expect(!unchecked.remote.deviceRevoked)
  }

  @Test func anotherEngineAnsweringAPhoneSaysThatItIsTriedAgain() throws {
    let access = try savedAccess(engineId: "paired")
    let json = #"{"engineId":"other","nonce":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="}"#
    let challenge = try JSONDecoder().decode(AuthChallengeEvent.self, from: Data(json.utf8))
    do {
      _ = try access.hello(challenge: challenge)
      Issue.record("a greeting of another engine was answered")
    } catch ClientFailure.remote(let kind, let text, _) {
      #expect(kind == ErrorKind.engine_identity_changed.rawValue)
      #expect(text == EngineVerification.anotherEngineText)
    }
    #expect(EngineVerification.anotherEngineText.contains("Trying again."))
    #expect(!ClientFailure.refusesCredential(kind: ErrorKind.engine_identity_changed.rawValue))
  }

  @Test func aLinkOfAnotherMachineOpensHereOnlyWhenItLeadsElsewhere() throws {
    let phone = EngineClient(credential: try savedAccess())
    for (text, refusal) in [
      ("http://localhost:8080", ClientPolicy.machineLocalAddress),
      ("ssh://box/", ClientPolicy.machineLinkNotOpened),
      ("https://example.com", nil),
    ] {
      let url = try #require(URL(string: text))
      #expect(machine().systemLinkRefusal(for: url) == refusal, "\(text)")
      #expect(phone.systemLinkRefusal(for: url) == refusal, "\(text)")
      #expect(EngineClient(socket: "").systemLinkRefusal(for: url) == nil, "\(text)")
    }
  }

  @Test func aNameTheBrowserMapsToThisComputerIsNotOpenedHere() throws {
    for text in [
      "http://local%C2%ADhost:3000/", "http://loc%E2%80%8Balhost/", "http://local%E2%81%A0host/",
      "http://127%E3%80%820.0.1/", "http://localhost%E3%80%82/", "http://a%E3%80%82localhost/",
    ] {
      let client = machine()
      let url = try #require(URL(string: text))
      // `URL` keeps the encoded characters, so the rule is what reads them.
      #expect(url.absoluteString == text)
      client.openSystemLink(url) { _ in Issue.record("opened \(text)") }
      #expect(client.problem == ClientPolicy.machineLocalAddress, "\(text)")
    }
  }

  @Test func aWebPaneIsNeverAskedOfARemoteEngineAndARefusedRoleSaysWhoDoesIt() async throws {
    let client = machine()
    var asked: [RequestMethod] = []
    client.requestStub = { method, _ in
      asked.append(method)
      throw ClientFailure.remote(ErrorKind.forbidden_role.rawValue, "role refused")
    }
    for call in [
      { _ = try await client.openWeb(workspaceId: "w", url: "https://example.com") },
      { _ = try await client.navigateWeb(paneId: "p", url: "https://example.com") },
      {
        try await client.reportWebNavigation(
          paneId: "p", navigationGeneration: "1", url: "https://example.com", title: "t",
          idempotencyKey: "k")
      },
      {
        try await client.reportWebConsoleCounts(
          paneId: "p", warnings: 1, errors: 0, idempotencyKey: "k")
      },
    ] {
      do {
        try await call()
        Issue.record("a web pane was asked of a remote engine")
      } catch ClientFailure.remote(_, let message, _) {
        #expect(message == ClientPolicy.machineNoWebPane)
      }
    }
    #expect(asked.isEmpty)
    // No page is drawn for a remote engine's pane either: the window shows the words instead.
    #expect(!client.drawsWebPanes && EngineClient(socket: "").drawsWebPanes)
    // A refusal of any other request keeps the engine's own words.
    do {
      _ = try await client.request(.engineStatus, .object([:]))
    } catch ClientFailure.remote(_, let message, _) {
      #expect(message == "role refused")
    }
    // The local engine's own refusal is shown as it is.
    let own = EngineClient(socket: "")
    own.requestStub = client.requestStub
    do { _ = try await own.request(.engineStatus, .object([:])) } catch ClientFailure.remote(
      _, let message, _)
    {
      #expect(message == "role refused")
    }
  }

  @Test func onlyAMacReachedBySshSaysTheSignedAppDecidesWhatItRefuses() {
    let refused = ClientFailure.remote(ErrorKind.forbidden_role.rawValue, "role refused")
    func words(_ system: MachineSystem?, _ route: EngineRouteKind, _ method: RequestMethod)
      -> String
    {
      var state = RemoteMachineState(scope: "m")
      state.system = system
      guard
        case ClientFailure.remote(_, let message, _) = state.shownRefusal(
          refused, of: method, over: route)
      else { return "" }
      return message
    }
    for method in [
      RequestMethod.projectTrustSet, .devicePairStart, .devicePairDecide, .deviceRevoke,
      .paneExperimentSet,
    ] {
      #expect(words(.macos, .ssh, method) == ClientPolicy.machineSignedAppOnly, "\(method)")
      // A Linux computer, a paired Mac, and a Mac whose system is not yet known say their own.
      #expect(words(.linux, .ssh, method) == "role refused", "\(method)")
      #expect(words(.macos, .paired, method) == "role refused", "\(method)")
      #expect(words(nil, .ssh, method) == "role refused", "\(method)")
    }
    // A request that is not the signed app's keeps the engine's words on a Mac over ssh too.
    #expect(words(.macos, .ssh, .engineStatus) == "role refused")
    #expect(words(.macos, .ssh, .taskDispatch) == "role refused")
  }

  @Test func theWelcomeOfARemoteEngineSaysWhichSystemItIs() throws {
    let client = machine()
    let welcome = try JsonValue.object([
      "engineVersion": .string("1"), "protocolVersion": .integer(1),
      "connectionId": .string("c"), "role": .string(Role.human_local.rawValue),
      "capabilities": .array([]), "dbId": .string("d"),
      "machine": .object(["name": .string("n"), "system": .string("linux")]),
    ]).decoded(Welcome.self)
    client.recordWelcome(welcome, client: "x", deviceId: nil)
    #expect(client.remote.system == .linux)
  }

  @Test func theLogoutWarningNamesTheEnginesAccountOnlyWhenItIsAUser() async throws {
    let client = machine()
    client.remote.user = "ana"
    client.requestStub = { _, _ in
      .object([
        "version": .string("1"), "generation": .integer(1),
        "ptyd": .object([
          "connected": .bool(true), "version": .integer(1), "generation": .integer(1),
        ]),
        "db": .object(["id": .string("d"), "schemaVersion": .integer(1)]),
        "keepsRunningAfterLogout": .bool(false),
      ])
    }
    #expect(client.remote.lingerWarning == nil)
    await client.checkLogoutBehaviour()
    let warning = try #require(client.remote.lingerWarning)
    #expect(warning.text == ClientPolicy.machineLingerWarning)
    #expect(warning.command == "\(ClientPolicy.machineLingerCommandFor) ana")
    client.remote.user = "a b; rm"
    #expect(client.remote.lingerWarning?.command == ClientPolicy.machineLingerCommand)
    client.remote.keepsRunningAfterLogout = true
    #expect(client.remote.lingerWarning == nil)
  }

  @Test func recheckingLogoutBehaviourReportsFailureWhileInitialCheckStaysQuiet() async {
    let client = machine()
    client.requestStub = { _, _ in throw ClientFailure.requestTimeout("engine.status") }
    await client.checkLogoutBehaviour()
    #expect(client.problem == nil)

    client.recheckLogoutBehaviour()
    for _ in 0..<200 where client.problem == nil { await Task.yield() }
    #expect(client.problem == ClientPolicy.requestNotAnswered)
  }

  @Test func everythingKeptForAMachineIsItsOwn() {
    #expect(machine().drafts === AgentPromptDrafts.shared)
    #expect(!EngineClient(socket: "").remote.isRemote && machine().remote.isRemote)
  }

  @Test func aRedialSaysTheDeviceIsGoneOnlyWhenTheEngineRefusesItAsUnauthorized() throws {
    let credential = try savedAccess()
    let redial = EngineClient(credential: credential)
    redial.credentialRejection = CredentialRefusal(
      kind: ErrorKind.unauthorized.rawValue, said: "")
    #expect(MachineRegistry.removal(after: redial) == .removed)
    // An access that cannot check the engine says nothing of what the engine holds.
    redial.credentialRejection = CredentialRefusal(kind: ClientFailure.pairAgain, said: "")
    #expect(MachineRegistry.removal(after: redial) == .stillListed)
    // A redial keeps the avatar packages and the drafts of this computer apart, like a machine's
    // own client.
    let registry = MachineRegistry(
      local: EngineClient(socket: ""), store: MemoryStore(), launcher: nil)
    registry.keepApart(redial)
    #expect(!redial.avatarPackages.isLocal)
    #expect(redial.drafts !== AgentPromptDrafts.shared)
  }

  @Test func aPairedMachineThatCannotBeReachedKeepsItsLastKnownWorkspaces() throws {
    let credential = try savedAccess()
    let workspace = Workspace(workspaceId: "w", name: "w", path: "/tmp", layout: .null)
    let remote = EngineClient(credential: credential)
    remote.remote = RemoteMachineState(scope: "m1")
    remote.upsertWorkspace(workspace)
    remote.disconnect()
    #expect(remote.workspaces.map(\.workspaceId) == ["w"])
    // The phone's own Mac is not shown from memory: the next connection may be another Mac's.
    let phone = EngineClient(credential: credential)
    phone.upsertWorkspace(workspace)
    phone.disconnect()
    #expect(phone.workspaces.isEmpty)
  }

  @Test func aPairedRouteDeclaresNoWebHostAndIsNotTheLocalRoute() throws {
    let credential = try savedAccess()
    let nonce = Data(repeating: 7, count: 32).base64EncodedString()
    let (hello, _) = try credential.hello(
      challenge: AuthChallengeEvent(nonce: nonce, engineId: "engine"))
    #expect(hello.capabilities == nil)
    // The handler of `web.command` answers on the local route only (`handleWebCommand`).
    #expect(EngineClient(credential: credential).route == .paired)
  }
}
