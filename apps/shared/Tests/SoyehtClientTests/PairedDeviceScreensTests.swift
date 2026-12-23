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
    return (
      EngineClient(credential: try savedAccess(address: "ws://127.0.0.1:\(port)")), server
    )
  }

  /// The selection after the replica was cleared, as the split view keeps it.
  private func kept(_ paneId: String, fillsDetail: Bool, by client: EngineClient) -> String? {
    PaneSidebarOrder(
      PaneSidebarSection.sections(workspaces: client.workspaces, panes: client.panes)
    )
    .reconciled(
      paneId, previous: order, preferred: client.selectedPaneId, fillsDetail: fillsDetail,
      connected: client.connected)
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
    let selection = kept("b1", fillsDetail: fillsDetail, by: client)
    let screens = PairedDeviceScreens(client, selection: selection)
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
    let screens = PairedDeviceScreens(
      client, selection: kept("b1", fillsDetail: fillsDetail, by: client))
    #expect(screens.detail == .pane("b1"))
    #expect(screens.home == .waiting(client.connectionText))
    #expect(PairedDeviceScreens(client, selection: nil).detail == .choosePane)
  }

  @Test func anAccessThatCannotCheckTheEngineSaysItsOwnReason() {
    let client = EngineClient(socket: "")
    client.credentialRejection = ClientFailure.pairAgain
    client.connectionText = "This device cannot check your computer. Pair again."
    #expect(
      PairedDeviceScreens(client, selection: "b1").detail
        == .status(.pairAgain(client.connectionText)))
  }

  @Test func aDeviceThatIsAcceptedAgainIsNoLongerRefused() throws {
    let client = EngineClient(credential: try savedAccess())
    client.credentialRejection = ErrorKind.unauthorized.rawValue
    client.recordWelcome(try engineWelcome(), client: "c", deviceId: "device")
    client.connected = true
    #expect(
      PairedDeviceScreens(client, selection: "b1")
        == .init(
          connected: true, connectionText: "", refusal: nil, selection: "b1"))
    // The next line it loses is only a lost one.
    client.disconnect()
    #expect(PairedDeviceScreens(client, selection: "b1").detail == .pane("b1"))
  }
}
