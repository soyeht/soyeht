import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

private func makePane(_ mode: PaneMode = .terminal, sizedBy: PaneSizedBy? = nil) -> Pane {
  var pane = PaneLayoutFixture.pane("p", workspace: "w", mode: mode)
  pane.sizedBy = sizedBy
  return pane
}

private let phoneHold = PaneSizedBy(
  deviceId: "phone", name: "iPhone", since: "2026-12-26T00:00:00Z", cols: 120, rows: 40)

@MainActor private func localClient(pane: Pane) -> EngineClient {
  let client = EngineClient(socket: "/tmp/sn-size-chip/engine.sock")
  client.connected = true
  client.connectionActor = Actor(role: .human_local, client: "mac", deviceId: nil)
  client.upsertPane(pane)
  return client
}

@MainActor @Test func chipShowsOnlyOnTerminalPanesHeldByAnotherDevice() {
  let client = localClient(pane: makePane())
  #expect(client.paneSizeChip(for: "p") == nil)
  client.upsertPane(makePane(.agent, sizedBy: phoneHold))
  #expect(client.paneSizeChip(for: "p") == nil)
  client.upsertPane(makePane(.terminal, sizedBy: phoneHold))
  let chip = client.paneSizeChip(for: "p")
  #expect(chip?.title == "Sized by iPhone")
  #expect(chip?.help == "iPhone shows this terminal at its own size. Click to take the size back.")
  #expect(chip?.accessibilityLabel == "Sized by iPhone")
  #expect(chip?.accessibilityHint == "Takes the size back")
  #expect(chip?.releasing == false)
  // The device that holds the size sees no chip; another paired device does.
  client.connectionActor = Actor(role: .human_device, client: "iphone", deviceId: "phone")
  #expect(client.paneSizeChip(for: "p") == nil)
  client.connectionActor = Actor(role: .human_device, client: "ipad", deviceId: "ipad")
  #expect(client.paneSizeChip(for: "p")?.title == "Sized by iPhone")
}

@MainActor @Test func takeBackSendsOnceWhileInFlightAndWaitsForEngineUpdate() async {
  let client = localClient(pane: makePane(.terminal, sizedBy: phoneHold))
  var (sent, finish): (Int, CheckedContinuation<Void, Never>?) = (0, nil)
  client.requestStub = { method, _ in
    if method == .paneSizeRelease {
      sent += 1
      await withCheckedContinuation { finish = $0 }
    }
    return .object([:])
  }
  #expect(client.takeBackPaneSize("p"))
  #expect(client.paneSizeChip(for: "p")?.releasing == true)
  #expect(!client.takeBackPaneSize("p"), "a second click while on its way sends nothing")
  await settle { finish != nil }
  #expect(sent == 1)
  finish?.resume()
  await settle { client.paneSizeChip(for: "p")?.releasing == false }
  #expect(client.paneSizeChip(for: "p") != nil, "stays until the engine drops sizedBy")
  client.upsertPane(makePane(.terminal, sizedBy: nil))
  #expect(client.paneSizeChip(for: "p") == nil)
}

@MainActor @Test func failedTakeBackReportsProblemAndAllowsRetry() async {
  let client = localClient(pane: makePane(.terminal, sizedBy: phoneHold))
  var sent = 0
  client.requestStub = { _, _ in
    sent += 1
    throw ClientFailure.remote(ErrorKind.internal_error.rawValue, "release refused")
  }
  #expect(client.takeBackPaneSize("p"))
  await settle { client.problem != nil && client.paneSizeChip(for: "p")?.releasing == false }
  #expect(sent == 1 && client.problem?.contains("release refused") == true)
  #expect(client.paneSizeChip(for: "p") != nil && client.takeBackPaneSize("p"))
}

@MainActor private final class FakeSizeControl: PaneSizeControl {
  var canClaimPaneSizes = true
  var claims = 0
  var releases: [String] = []
  var onClaim: (@MainActor () async throws -> Void)?

  func claimPaneSize(_ paneId: String, _ grid: TerminalGrid) async throws {
    claims += 1
    try await onClaim?()
  }
  func releasePaneSize(_ paneId: String) async throws { releases.append(paneId) }
  func paneSizeHeldElsewhere(_ paneId: String) -> Bool { false }
  func paneSizeHeldHere(_ paneId: String) -> Bool { false }
}

@MainActor @Test func failedClaimAfterLeavingReleasesAndDoesNotRetryWhileHeld() async {
  let control = FakeSizeControl()
  let claims = PaneSizeClaims(control: control)
  claims.settleDelay = .zero
  let owner = NSObject()
  var finishClaim: CheckedContinuation<Void, Error>?
  control.onClaim = { try await withCheckedThrowingContinuation { finishClaim = $0 } }

  claims.hold("p", owner: owner)
  claims.report("p", grid: TerminalGrid(cols: 80, rows: 24))
  await settle { finishClaim != nil }
  claims.letGo("p", owner: owner)
  finishClaim?.resume(throwing: ClientFailure.remote(ErrorKind.internal_error.rawValue, "timeout"))
  await settle { claims.isIdle }
  #expect(control.claims == 1 && control.releases == ["p"])

  control.onClaim = { throw ClientFailure.remote(ErrorKind.pane_busy.rawValue, "busy") }
  claims.hold("p", owner: owner)
  await settle { claims.isIdle }
  #expect(control.claims == 2 && control.releases == ["p"])
}
