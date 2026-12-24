import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// A client whose person asked for something that failed with `failure` while the connection was
/// down, as both apps ask (`perform`), and whose connection then returned.
@MainActor private func reconnected(after failure: ClientFailure, mac: Bool) async throws
  -> (told: String?, left: String?)
{
  let client = EngineClient(socket: "/tmp/lost-connection-problem.sock")
  client.requestStub = { _, _ in throw failure }
  client.perform { _ = try await client.request(.usageList, .object([:])) }
  await settle { client.problem != nil }
  let told = client.problem
  client.requestStub = { _, _ in .object([:]) }
  try await client.settleConnection(followsEveryTerminal: mac)
  return (told, client.problem)
}

/// The Mac follows every terminal and the iPhone those on screen; both alerts show `problem`.
@MainActor @Test(arguments: [true, false])
func aLostConnectionIsNoLongerAProblemOnceItIsBack(mac: Bool) async throws {
  let problem = try await reconnected(after: .disconnected, mac: mac)
  #expect(problem.told == ClientFailure.disconnected.localizedDescription)
  #expect(problem.left == nil)
}

@MainActor @Test(arguments: [true, false])
func aProblemOfAnotherKindWaitsForThePersonAcrossAReconnection(mac: Bool) async throws {
  let refused = ClientFailure.remote(ErrorKind.pane_busy.rawValue, "The pane is busy")
  let problem = try await reconnected(after: refused, mac: mac)
  #expect(problem.told == "The pane is busy")
  #expect(problem.left == "The pane is busy")
}

/// The cause is of the last problem: one that comes after the lost connection is not cleared.
@MainActor @Test func aProblemThatReplacesTheLostConnectionStays() async throws {
  let client = EngineClient(socket: "/tmp/lost-connection-replaced.sock")
  client.tell(ClientFailure.disconnected)
  client.problem = "The layout was not changed."
  try await client.settleConnection(followsEveryTerminal: false)
  #expect(client.problem == "The layout was not changed.")
}
