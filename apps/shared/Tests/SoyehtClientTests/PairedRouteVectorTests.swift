import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// How the route to a paired machine ends and what the person is told, run against
/// `contracts/vectors/paired-route.json`, which the desktop client passes too (contract 22,
/// section 5). The addresses that are the machine's own are `own-address.json`.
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
  func reason(_ error: Error, wasUp: Bool = false, at address: URL = address) -> String? {
    PairedRouteEnd.reason(of: error, wasUp: wasUp, address: address)?.vectorName
  }
  func remote(_ kind: String) -> Error { ClientFailure.remote(kind, "") }
  #expect(reason(ClientFailure.disconnected, wasUp: true) == "ended")
  #expect(reason(remote(EngineVerification.notYourMac)) == "not_paired_engine")
  #expect(reason(remote(EngineVerification.noProof)) == "not_paired_engine")
  #expect(reason(remote(ErrorKind.unauthorized.rawValue)) == "revoked")
  #expect(reason(remote(ErrorKind.engine_identity_changed.rawValue)) == "revoked")
  #expect(reason(remote(ErrorKind.protocol_version_unsupported.rawValue)) == "version")
  #expect(reason(ClientFailure.unsupportedProtocolVersion) == "version")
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

@Test func anAddressOfTheMachineItselfIsTheRowsOfTheVector() throws {
  for entry in ContractVector.cases(try ContractVector.load("own-address"), "addresses") {
    let text = try need(entry["address"].string, "address")
    let url = try #require(URL(string: text), "\(text)")
    #expect(RemoteMachineState.isMachineLocal(url) == entry["own"].bool, "\(text)")
  }
}

@Test func anEngineThatGreetsAsAnotherSavedMachineGetsNoHelloAndNoToken() throws {
  let credential = DeviceCredential(
    engineId: "engine-a", deviceId: "device-a",
    address: try #require(URL(string: "ws://100.64.0.1:8291")),
    token: "token-a", key: Data(repeating: 1, count: 32), engineKey: Data(repeating: 2, count: 32))
  let nonce = Data(repeating: 7, count: 32).base64EncodedString()
  // The credential is the saved machine's, chosen by the machine and not by what the other side
  // says it is: another machine's id in the greeting makes no `hello`, so the token never leaves.
  do {
    _ = try credential.hello(challenge: AuthChallengeEvent(nonce: nonce, engineId: "engine-b"))
    Issue.record("a hello was made for an engine that is not the saved one")
  } catch ClientFailure.remote(let kind, _, _) {
    #expect(kind == ErrorKind.engine_identity_changed.rawValue)
    #expect(PairedRouteEnd.reason(for: .engineIdentityChanged) == .revoked)
  }
  let (hello, _) = try credential.hello(
    challenge: AuthChallengeEvent(nonce: nonce, engineId: "engine-a"))
  #expect(hello.deviceToken == "token-a")
}
