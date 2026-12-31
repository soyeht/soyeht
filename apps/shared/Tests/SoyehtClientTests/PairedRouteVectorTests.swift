import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// How the route to a paired machine ends and what the person is told, run against
/// `contracts/vectors/paired-route.json`, which the desktop client passes too (contract 22,
/// section 5). The links that open on this computer are the rows of `own-address.json`.
private func paired() throws -> JsonValue { try ContractVector.load("paired-route") }

@Test func eachWayAPairedConnectionEndsHasTheReasonOfTheVector() throws {
  let ends = ContractVector.cases(try paired(), "ends")
  for entry in ends {
    let name = try need(entry["cause"].string, "cause")
    let cause = try #require(PairedRouteCause.allCases.first { $0.name == name }, "\(name)")
    #expect(PairedRouteEnd.reason(for: cause).vectorName == entry["reason"].string, "\(name)")
  }
  #expect(
    Set(PairedRouteCause.allCases.map(\.name))
      == Set(try ends.map { try need($0["cause"].string, "cause") }))
}

@Test func aFailureOfARealConnectionIsTheCauseThatItIs() throws {
  let address = try #require(URL(string: "ws://100.64.0.1:8291"))
  let loopback = try #require(URL(string: "ws://127.0.0.1:8291"))
  func reason(_ error: Error, wasUp: Bool = false, at address: URL = address) -> String? {
    PairedRouteEnd.reason(of: error, wasUp: wasUp, address: address)?.vectorName
  }
  func remote(_ kind: String) -> Error { ClientFailure.remote(kind, "") }
  #expect(reason(ClientFailure.disconnected, wasUp: true) == "ended")
  #expect(reason(remote(EngineVerification.notYourMac)) == "not_paired_engine")
  #expect(reason(remote(EngineVerification.noProof)) == "not_paired_engine")
  #expect(reason(remote(ErrorKind.unauthorized.rawValue)) == "revoked")
  #expect(reason(remote(ErrorKind.connection_limit_reached.rawValue)) == "connection_limit")
  // A greeting that names another engine is another engine answering: the timer dials again.
  #expect(reason(remote(ErrorKind.engine_identity_changed.rawValue)) == "not_paired_engine")
  #expect(reason(remote(ClientFailure.pairAgain)) == "revoked")
  #expect(reason(remote(ErrorKind.protocol_version_unsupported.rawValue)) == "version")
  #expect(reason(ClientFailure.unsupportedProtocolVersion) == "version")
  // A dial that fails fast is the system's error, not a `ClientFailure`: it is a failed dial.
  // Which of the two depends on this computer's way to the address, so it is the rule's own.
  #expect(
    reason(URLError(.cannotConnectToHost))
      == PairedRouteEnd.dialReason(
        engine: "100.64.0.1", source: PairedRouteEnd.source(towards: "100.64.0.1")
      )
      .vectorName)
  #expect(reason(URLError(.cannotConnectToHost), at: loopback) == "unreachable")
  #expect(reason(URLError(.networkConnectionLost), wasUp: true) == "ended")
  #expect(reason(ClientFailure.invalidFrame) == nil)
  #expect(reason(remote(ErrorKind.forbidden_role.rawValue)) == nil)
  // A saved access that names no address cannot check the engine: pair again.
  #expect(reason(ClientFailure.disconnected, at: URL(fileURLWithPath: "/no-host")) == "revoked")
}

@Test func aDialThatFailsIsNoTailnetOnlyWhenTheWayToATailnetAddressStartsFromNone() throws {
  for entry in ContractVector.cases(try paired(), "dials") {
    let engine = try need(entry["engine"].string, "engine")
    let reason = PairedRouteEnd.dialReason(engine: engine, source: entry["source"].string)
    #expect(reason.vectorName == entry["reason"].string, "\(entry["why"].string ?? engine)")
  }
}

@Test func theWayFromThisComputerToAnAddressStartsFromAnAddressOfItsOwn() {
  // Nothing is sent: the loopback address is reached from the loopback address.
  #expect(PairedRouteEnd.source(towards: "127.0.0.1") == "127.0.0.1")
  #expect(PairedRouteEnd.source(towards: "not an address") == nil)
}

@Test func theStatesAndTheRetriesOfThePairedRouteAreTheVectors() throws {
  let vector = try paired()
  for name in try ContractVector.strings(vector["states"], "states") {
    #expect(RouteEndReason.allCases.contains { $0.vectorName == name }, "\(name)")
  }
  let retried = try ContractVector.strings(vector["retried"], "retried")
  for reason in RouteEndReason.allCases {
    #expect(reason.retriedByTimer == retried.contains(reason.vectorName), "\(reason)")
  }
}

@Test func onlyAnAddressKnownToLeadElsewhereOpensHere() throws {
  for entry in ContractVector.cases(try ContractVector.load("own-address"), "addresses") {
    let text = try need(entry["address"].string, "address")
    let words =
      entry["unread"].bool == true
      ? ClientPolicy.machineLinkNotOpened : ClientPolicy.machineLocalAddress
    let expected = try need(entry["own"].bool, "own") ? words : nil
    #expect(MachineAddress.refusal(of: text)?.text == expected, "\(text)")
  }
}

@Test func anEngineThatGreetsAsAnotherSavedMachineGetsNoHelloAndNoToken() throws {
  let credential = try savedAccess(engineId: "engine-a", deviceId: "device-a", token: "token-a")
  let nonce = Data(repeating: 7, count: 32).base64EncodedString()
  // The credential is the saved machine's, chosen by the machine and not by what the other side
  // says it is: another machine's id in the greeting makes no `hello`, so the token never leaves.
  do {
    _ = try credential.hello(challenge: AuthChallengeEvent(nonce: nonce, engineId: "engine-b"))
    Issue.record("a hello was made for an engine that is not the saved one")
  } catch ClientFailure.remote(let kind, _, _) {
    #expect(kind == ErrorKind.engine_identity_changed.rawValue)
    #expect(PairedRouteEnd.reason(for: .engineIdentityChanged) == .notPairedEngine)
  }
  let (hello, _) = try credential.hello(
    challenge: AuthChallengeEvent(nonce: nonce, engineId: "engine-a"))
  #expect(hello.deviceToken == "token-a")
}

@MainActor @Test func aLastEndThatNothingSaysAnymoreIsNotKept() async throws {
  let credential = try savedAccess(address: "ws://127.0.0.1:1")
  let client = EngineClient(credential: credential)
  client.remote = RemoteMachineState(scope: "m1")
  // Tailscale was off; now the way is there and the machine's engine is stopped: the dial is
  // refused by the system, and the window no longer says there is no tailnet.
  client.remote.lastEnd = .noTailnet
  _ = client.routeFailure(URLError(.cannotConnectToHost))
  #expect(client.remote.lastEnd == .unreachable)
  // An end that is none of the route's says nothing: what an earlier end said is gone.
  client.remote.lastEnd = .notPairedEngine
  _ = client.routeFailure(ClientFailure.invalidFrame)
  #expect(client.remote.lastEnd == nil)
  // A welcome ends whatever the failed dials said.
  client.remote.lastEnd = .noTailnet
  client.recordWelcome(try engineWelcome(), client: "c", deviceId: "device")
  #expect(client.remote.lastEnd == nil)
  // And a real dial that the system refuses is a failed dial.
  client.remote.lastEnd = .noTailnet
  client.start()
  defer { client.stop() }
  #expect(await settles(within: 5000) { client.remote.lastEnd == .unreachable })
}

func engineWelcome() throws -> Welcome {
  try JsonValue.object([
    "engineVersion": .string("1"), "protocolVersion": .integer(1), "connectionId": .string("c"),
    "role": .string("human_device"), "capabilities": .array([]), "dbId": .string("d"),
  ]).decoded(Welcome.self)
}

@MainActor @Test func aLiveConnectionFailureReturnsFromApplyForRouteFailureAndStopsRetrying()
  async throws
{
  let client = EngineClient(credential: try savedAccess(address: "ws://127.0.0.1:1"))
  client.remote = RemoteMachineState(scope: "m1")
  let wire = client.makeWire()
  client.channel.attach(wire)
  client.connected = true
  defer { client.disconnect() }

  let dropQueue = IncomingQueue(limitBytes: ClientPolicy.capsIncomingQueueBytes)
  _ = dropQueue.push(.failure(ClientFailure.disconnected))
  let dropped = try #require(await client.apply(dropQueue, from: wire))
  #expect(client.connected)
  let dropMapped = client.routeFailure(dropped)
  #expect(client.remote.lastEnd == .ended)
  #expect(!client.stopsRetrying(after: dropMapped))

  let overflow = IncomingQueue(limitBytes: 1)
  overflow.finish(failing: ClientFailure.invalidStream)
  let streamError = try #require(await client.apply(overflow, from: wire))
  #expect(streamError.localizedDescription == ClientFailure.invalidStream.localizedDescription)

  let revokeQueue = IncomingQueue(limitBytes: ClientPolicy.capsIncomingQueueBytes)
  _ = revokeQueue.push(
    .message(
      .object([
        "jsonrpc": .string("2.0"),
        "error": .object([
          "message": .string("Revoked"),
          "data": .object(["kind": .string(ErrorKind.unauthorized.rawValue)]),
        ]),
      ])))
  let refused = try #require(await client.apply(revokeQueue, from: wire))
  #expect(client.connected)
  _ = revokeQueue.push(.message(.object(["jsonrpc": .string("2.0")])))
  #expect(revokeQueue.queuedBytes == 0, "nothing waits in a queue that nobody applies")
  let revokeMapped = client.routeFailure(refused)
  #expect(client.remote.deviceRevoked && client.remote.lastEnd == .revoked)
  #expect(client.stopsRetrying(after: revokeMapped))
  #expect(client.routeProblem != nil)
}
