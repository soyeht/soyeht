import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// What a paired phone or tablet shows with a pane open when its engine goes away (`fillsDetail` is
/// the tablet: the list beside the pane).
@MainActor struct PairedDeviceScreensTests {
  private let order = PaneSidebarOrder(workspaces: [["a1", "a2"], ["b1"]])

  /// A client whose engine answers each `hello` with `refusal`, or hangs up when it has none.
  private func client(
    answering refusal: DialedServer.Refusal?
  ) async throws -> (EngineClient, DialedServer) {
    let server = try DialedServer(engineId: "engine", refusal: refusal)
    let port = try await server.start()
    let client = EngineClient(credential: try savedAccess(address: "ws://127.0.0.1:\(port)"))
    client.greetingTimeout = .seconds(86_400)
    return (client, server)
  }

  /// The screens of `client` with the pane "b1" open: the selection is the one the split view keeps
  /// after the replica was cleared.
  private func screens(of client: EngineClient, fillsDetail: Bool) -> PairedDeviceScreens {
    let kept = PaneSidebarOrder(
      PaneSidebarSection.sections(workspaces: client.workspaces, panes: client.panes)
    )
    .reconciled(
      "b1", previous: order, preferred: client.selectedPaneId, fillsDetail: fillsDetail,
      connected: client.connected)
    return PairedDeviceScreens(client, selection: kept)
  }

  @Test(arguments: [false, true])
  func aRefusedDeviceIsToldToPairAgainOnThePaneItHadOpen(fillsDetail: Bool) async throws {
    let (client, server) = try await client(
      answering: .init(kind: .unauthorized, message: "Unknown or revoked device"))
    defer {
      client.stop()
      server.stop()
    }
    client.start()
    #expect(await settle { client.credentialRejected })
    let screens = screens(of: client, fillsDetail: fillsDetail)
    // The shared words, not the engine's, on the pane as on the home.
    let told = PairedDeviceStatus.pairAgain(ClientPolicy.deviceRevoked)
    #expect(screens.detail == .status(told))
    #expect(screens.home == told)
    // With nothing selected a tablet does not invite the person to choose a pane that is not there.
    #expect(PairedDeviceScreens(client, selection: nil).detail == .status(told))
  }

  @Test(arguments: [false, true])
  func aLostConnectionKeepsThePaneAndTheHomeWaits(fillsDetail: Bool) async throws {
    let (client, server) = try await client(answering: nil)
    defer {
      client.stop()
      server.stop()
    }
    client.start()
    // It dials again: the second `hello` is a reconnection.
    #expect(await settle { server.requests.count >= 2 })
    #expect(!client.credentialRejected)
    let screens = screens(of: client, fillsDetail: fillsDetail)
    #expect(screens.detail == .pane("b1"))
    #expect(screens.home == .waiting(client.connectionText))
    #expect(PairedDeviceScreens(client, selection: nil).detail == .choosePane)
  }

  /// The device is known, it only holds too many connections: no lock and no "pair again".
  @Test(arguments: [false, true])
  func aDeviceAtItsConnectionLimitWaitsAndKeepsItsPairing(fillsDetail: Bool) async throws {
    let (client, server) = try await client(
      answering: .init(kind: .connection_limit_reached, message: "The engine's own words"))
    defer {
      client.stop()
      server.stop()
    }
    // What an older refusal said is over once the engine knows the device again.
    client.credentialRejection = revoked
    // The waits pass at once; each is added to the refusals that came before it.
    let waits = Waits()
    client.wake.clock = RestClock(
      now: { waits.now },
      sleep: { duration in
        waits.pass(duration, after: server.requests.count)
        await Task.yield()
      })
    client.start()
    #expect(await settle { server.requests.count >= 8 })
    #expect(!client.credentialRejected)
    let screens = screens(of: client, fillsDetail: fillsDetail)
    #expect(screens.detail == .pane("b1"))
    #expect(screens.home == .waiting(ClientPolicy.deviceConnectionLimit))
    // It climbs to the ceiling and stays there while the limit holds.
    #expect(
      (1...7).map { waits.passed(after: $0) } == [1, 2, 4, 8, 16, 30, 30].map { .seconds($0) })
  }

  @Test func theLockKeepsTheRefusalsOwnReasonWhenALaterDialFailsForAnother() {
    let client = EngineClient(socket: "")
    let own = "This device cannot check your computer. Pair again."
    client.credentialRejection = CredentialRefusal(kind: ClientFailure.pairAgain, said: own)
    client.connectionText = "Connection interrupted. Reconnecting…"
    #expect(PairedDeviceScreens(client, selection: "b1").detail == .status(.pairAgain(own)))
  }

  @Test func aDeviceThatIsAcceptedAgainIsNoLongerRefused() throws {
    let client = EngineClient(credential: try savedAccess())
    client.credentialRejection = revoked
    client.recordWelcome(try engineWelcome(), client: "c", deviceId: "device")
    #expect(!client.credentialRejected)
    // The next line it loses is only a lost one.
    client.disconnect()
    #expect(PairedDeviceScreens(client, selection: "b1").detail == .pane("b1"))
  }

  private let revoked = CredentialRefusal(
    kind: ErrorKind.unauthorized.rawValue, said: "Unknown or revoked device")
}

/// The time a client rested, by how many times the engine had refused it.
private final class Waits: @unchecked Sendable {
  private let lock = NSLock()
  private var time = ContinuousClock.now
  private var rested: [Int: Duration] = [:]

  var now: ContinuousClock.Instant { lock.withLock { time } }

  func pass(_ duration: Duration, after refusals: Int) {
    lock.withLock {
      time += duration
      rested[refusals, default: .zero] += duration
    }
  }

  func passed(after refusals: Int) -> Duration { lock.withLock { rested[refusals] ?? .zero } }
}
