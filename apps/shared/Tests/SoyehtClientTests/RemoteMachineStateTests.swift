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

  @Test func anAddressOfTheMachineItselfIsNotOpenedHere() throws {
    for text in [
      "http://localhost:3000", "http://127.0.0.1/x", "http://[::1]:80", "http://a.localhost",
    ] {
      #expect(RemoteMachineState.isMachineLocal(try #require(URL(string: text))), "\(text)")
    }
    for text in ["https://example.com", "http://192.168.1.4", "http://127.0.0.1.example.com"] {
      #expect(!RemoteMachineState.isMachineLocal(try #require(URL(string: text))), "\(text)")
    }
    let loopback = try #require(URL(string: "http://localhost:8080"))
    #expect(machine().systemLinkRefusal(for: loopback) == ClientPolicy.machineLocalAddress)
    #expect(EngineClient(socket: "").systemLinkRefusal(for: loopback) == nil)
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

  @Test func everythingKeptForAMachineIsItsOwnAndTheLocalFacesAreLeftAlone() {
    let faces = AvatarFaces(root: URL(fileURLWithPath: "/tmp/data/avatar-faces"))
    #expect(faces.scoped(to: nil).root == faces.root)
    let scoped = faces.scoped(to: "m1").root.path
    #expect(scoped == "/tmp/data/avatar-faces-machines/m1")
    #expect(!scoped.hasPrefix(faces.root.path + "/"))
    #expect(machine().drafts === AgentPromptDrafts.shared)
    #expect(!EngineClient(socket: "").remote.isRemote && machine().remote.isRemote)
  }

  @Test func aRedialSaysTheDeviceIsGoneOnlyWhenTheEngineRefusesItAsUnauthorized() throws {
    let credential = try savedAccess()
    let redial = EngineClient(credential: credential)
    redial.credentialRejection = ErrorKind.unauthorized.rawValue
    #expect(MachineRegistry.removal(after: redial) == .removed)
    // An engine that says the access is for another engine did not hold this device.
    redial.credentialRejection = ErrorKind.engine_identity_changed.rawValue
    #expect(MachineRegistry.removal(after: redial) == .stillListed)
    // A redial keeps the avatar packages of this computer apart like a machine's own client.
    let registry = MachineRegistry(
      local: EngineClient(socket: ""), store: MemoryStore(), launcher: nil)
    registry.keepApart(redial, from: "m1")
    #expect(redial.avatarPackages.scope == "m1")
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
