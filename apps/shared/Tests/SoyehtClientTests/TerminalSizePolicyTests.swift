import Foundation
import SoyehtProtocol
import SwiftTerm
import Testing

@testable import SoyehtClient

private let mac = TerminalGrid(cols: 200, rows: 50)
private let screen = TerminalGrid(cols: 90, rows: 30)

@Test func followingTheMacNeverAsksForAResize() {
  // Shown for the first time, after a rotation, after a text size change: only the view's
  // grid moves to the pane's, nothing goes to the engine.
  #expect(
    TerminalSizePolicy.reconcile(
      mode: .followMac, pane: mac, local: screen, announced: false, requestInFlight: false)
      == .adopt(mac))
  #expect(
    TerminalSizePolicy.reconcile(
      mode: .followMac, pane: mac, local: mac, announced: false, requestInFlight: false) == .none)
  #expect(
    TerminalSizePolicy.layoutChanged(mode: .followMac, pane: mac, natural: screen) == .adopt(mac))
}

@Test func followingTheMacWaitsForAPaneItDoesNotKnow() {
  #expect(TerminalSizePolicy.layoutChanged(mode: .followMac, pane: nil, natural: screen) == .none)
  #expect(
    TerminalSizePolicy.layoutChanged(
      mode: .followMac, pane: TerminalGrid(cols: 0, rows: 0), natural: screen) == .none)
  #expect(
    TerminalSizePolicy.reconcile(
      mode: .followMac, pane: TerminalGrid(cols: 0, rows: 0), local: screen, announced: false,
      requestInFlight: false) == .none)
}

@Test func fittingThisScreenAsksOnceThenFollowsLaterChangesOfThePane() {
  #expect(
    TerminalSizePolicy.reconcile(
      mode: .fitThisScreen, pane: mac, local: screen, announced: false, requestInFlight: false)
      == .request(screen))
  #expect(
    TerminalSizePolicy.reconcile(
      mode: .fitThisScreen, pane: screen, local: screen, announced: true, requestInFlight: false)
      == .none)
  // Someone else resized the pane afterwards: show what the pane holds.
  #expect(
    TerminalSizePolicy.reconcile(
      mode: .fitThisScreen, pane: mac, local: screen, announced: true, requestInFlight: false)
      == .adopt(mac))
}

@Test func fittingThisScreenDoesNotFightItsOwnRequestInFlight() {
  #expect(
    TerminalSizePolicy.reconcile(
      mode: .fitThisScreen, pane: mac, local: screen, announced: true, requestInFlight: true)
      == .none)
  #expect(
    TerminalSizePolicy.layoutChanged(mode: .fitThisScreen, pane: mac, natural: screen)
      == .request(screen))
  #expect(
    TerminalSizePolicy.layoutChanged(
      mode: .fitThisScreen, pane: mac, natural: TerminalGrid(cols: 0, rows: 5)) == .none)
}

@MainActor @Test func paneSizeModeIsPerPaneAndStartsByFollowingTheMac() {
  let modes = TerminalSizeModeStore()
  #expect(modes.mode(for: "pane-a") == .followMac)
  _ = modes.choose(.fitThisScreen, for: "pane-a", paneGrid: mac)
  #expect(modes.mode(for: "pane-a") == .fitThisScreen)
  #expect(modes.mode(for: "pane-b") == .followMac)
  _ = modes.choose(.followMac, for: "pane-a", paneGrid: screen)
  #expect(modes.mode(for: "pane-a") == .followMac)
}

@MainActor @Test func leavingAFitAsksForTheSizeThePaneHadBefore() {
  let modes = TerminalSizeModeStore()
  #expect(modes.choose(.fitThisScreen, for: "pane-a", paneGrid: mac) == nil)
  // Choosing it twice must not replace the remembered size with the fitted one.
  #expect(modes.choose(.fitThisScreen, for: "pane-a", paneGrid: screen) == nil)
  #expect(modes.choose(.followMac, for: "pane-a", paneGrid: screen) == mac)
  // Already following: nothing to restore.
  #expect(modes.choose(.followMac, for: "pane-a", paneGrid: screen) == nil)
}

@MainActor @Test func leavingAFitDoesNothingWhenThereIsNothingToRestore() {
  let modes = TerminalSizeModeStore()
  _ = modes.choose(.fitThisScreen, for: "pane-a", paneGrid: mac)
  #expect(modes.choose(.followMac, for: "pane-a", paneGrid: mac) == nil)
  _ = modes.choose(.fitThisScreen, for: "pane-b", paneGrid: nil)
  #expect(modes.choose(.followMac, for: "pane-b", paneGrid: screen) == nil)
}

private func terminalPane(
  cols: UInt32, rows: UInt32, sizedBy: PaneSizedBy? = nil
) -> Pane {
  Pane(
    paneId: "pane-a", workspaceId: "workspace-a", name: "shell", cwd: "/", mode: .terminal,
    state: .idle, source: .none, confidence: 1, phrase: "", generation: 1, cols: cols,
    rows: rows, record: false, sizedBy: sizedBy)
}

private let phoneClaim = PaneSizedBy(
  deviceId: "phone", name: "Phone", since: "2026-01-01T00:00:00Z", cols: 120, rows: 40)

private func sizedView() -> TerminalView {
  TerminalView(frame: CGRect(x: 0, y: 0, width: 640, height: 400))
}

@MainActor private func fittingHost(
  pane: Pane? = nil, onResize: @escaping (String?, Int, Int) -> Void
) -> TerminalHost {
  let client = EngineClient(socket: "/tmp/sn-render-only/engine.sock")
  if let pane { client.panes = [pane] }
  return TerminalHost(
    client: client, paneId: "pane-a", acceptsInput: true, sizeMode: .fitThisScreen,
    resizeTerminal: onResize)
}

@MainActor @Test func aChoiceOfTheSinglePaneScreenNeverChangesACardsMode() {
  let modes = TerminalSizeModeStore()
  #expect(modes.claimMode(for: "p") == .fitThisScreen && modes.mode(for: "p") == .followMac)
  // A card that follows the computer stays so whatever the screen chooses, so it sends no resize
  // of its own grid.
  for choice in [TerminalSizeMode.followMac, .fitThisScreen] {
    modes.setClaimMode(choice, for: "p")
    #expect(modes.claimMode(for: "p") == choice && modes.mode(for: "p") == .followMac)
  }
  // And a card's fit and its way back are its own.
  #expect(modes.choose(.fitThisScreen, for: "q", paneGrid: TerminalGrid(cols: 80, rows: 24)) == nil)
  #expect(modes.claimMode(for: "q") == .fitThisScreen && modes.mode(for: "q") == .fitThisScreen)
  modes.setClaimMode(.followMac, for: "q")
  #expect(
    modes.choose(.followMac, for: "q", paneGrid: TerminalGrid(cols: 30, rows: 10))
      == TerminalGrid(cols: 80, rows: 24))
  #expect(modes.claimMode(for: "q") == .followMac)
}

@MainActor @Test func showingAPaneWhileFollowingTheMacTakesItsSizeAndSendsNothing() {
  let client = EngineClient(socket: "/tmp/sn-render-only/engine.sock")
  var resizes: [(String?, Int, Int)] = []
  let host = TerminalHost(
    client: client, paneId: "pane-a", acceptsInput: true, sizeMode: .followMac,
    resizeTerminal: { resizes.append(($0, $1, $2)) })
  let view = TerminalView(frame: .zero)

  host.update(view, pane: terminalPane(cols: 200, rows: 50), connectionRevision: 1)
  #expect(view.getTerminal().cols == 200)
  #expect(view.getTerminal().rows == 50)

  // The Mac resizes the pane later, and the view takes the new size without asking.
  host.update(view, pane: terminalPane(cols: 120, rows: 40), connectionRevision: 1)
  #expect(view.getTerminal().cols == 120)
  #expect(resizes.isEmpty)
}

@MainActor @Test func showingAPaneWhileFittingAsksOnceAndWaitsForTheAnswer() {
  var resizes: [(String?, Int, Int)] = []
  let host = fittingHost { resizes.append(($0, $1, $2)) }
  let view = sizedView()
  let local = view.getTerminal().cols

  host.update(view, pane: terminalPane(cols: 200, rows: 50), connectionRevision: 1)
  host.update(view, pane: terminalPane(cols: 200, rows: 50), connectionRevision: 1)

  // One request, and the pane's old size did not pull the view back while it was in flight.
  #expect(resizes.count == 1)
  #expect(resizes.first?.1 == local)
  #expect(view.getTerminal().cols == local)
}

@MainActor @Test func reconnectingWhileAnotherDeviceHoldsTheSizeAdoptsAndSendsNothing() {
  var resizes: [(String?, Int, Int)] = []
  let host = fittingHost { resizes.append(($0, $1, $2)) }
  let view = sizedView()
  let held = terminalPane(cols: 50, rows: 30, sizedBy: phoneClaim)

  host.update(view, pane: held, connectionRevision: 1)
  host.update(view, pane: held, connectionRevision: 2)
  #expect(resizes.isEmpty)
  #expect(view.getTerminal().cols == 50 && view.getTerminal().rows == 30)

  // When the holder releases, the view adopts the restored Mac size without sending the phone's.
  host.update(view, pane: terminalPane(cols: 120, rows: 40), connectionRevision: 2)
  #expect(resizes.isEmpty)
  #expect(view.getTerminal().cols == 120 && view.getTerminal().rows == 40)
}

@MainActor @Test func resizingWhileAnotherDeviceHoldsTheSizeSendsNaturalAndReturnsToPaneGrid() {
  #expect(
    TerminalSizePolicy.layoutChanged(
      mode: .fitThisScreen, pane: screen, natural: mac, heldElsewhere: true)
      == .requestAndAdopt(request: mac, adopt: screen))
  let held = terminalPane(cols: 50, rows: 30, sizedBy: phoneClaim)
  var resizes: [(String?, Int, Int)] = []
  let host = fittingHost(pane: held) { resizes.append(($0, $1, $2)) }
  let view = sizedView()

  host.sizeChanged(source: view, newCols: 140, newRows: 45)
  #expect(resizes.count == 1 && resizes[0].1 == 140 && resizes[0].2 == 45)
  #expect(view.getTerminal().cols == 50 && view.getTerminal().rows == 30)

  // No two-second grace period: an immediate update still follows the holder's grid.
  let rotated = terminalPane(cols: 40, rows: 60, sizedBy: phoneClaim)
  host.update(view, pane: rotated, connectionRevision: 1)
  #expect(view.getTerminal().cols == 40 && view.getTerminal().rows == 60)
}

@MainActor @Test func aDeviceThatAsksForTheSizeFollowsTheOneThatHoldsIt() {
  let held = terminalPane(cols: 50, rows: 30, sizedBy: phoneClaim)
  for (device, follows) in [("tablet", true), ("phone", false)] {
    var resizes = 0
    let host = fittingHost(pane: held) { _, _, _ in resizes += 1 }
    host.client.connectionActor = Actor(role: .human_local, client: "ios", deviceId: device)
    host.updateSizeClaim("pane-a")
    let view = sizedView()
    host.update(view, pane: held, connectionRevision: 1)
    #expect((view.getTerminal().cols == 50) == follows)
    #expect((view.getTerminal().rows == 30) == follows)
    #expect(resizes == 0)
  }
}

@MainActor @Test func aClaimingDeviceClaimsItsNaturalSizeAfterAnotherDeviceReleases() {
  let held = terminalPane(cols: 50, rows: 30, sizedBy: phoneClaim)
  let host = fittingHost(pane: held) { _, _, _ in }
  host.client.connectionActor = Actor(role: .human_local, client: "ios", deviceId: "tablet")
  host.updateSizeClaim("pane-a")
  let view = sizedView()
  let natural = TerminalGrid(cols: view.getTerminal().cols, rows: view.getTerminal().rows)

  host.update(view, pane: held, connectionRevision: 1)
  #expect(view.getTerminal().cols == 50 && view.getTerminal().rows == 30)
  #expect(host.requestedSize == nil)

  host.update(view, pane: terminalPane(cols: 120, rows: 40), connectionRevision: 1)
  #expect(host.requestedSize?.grid == natural)

  let confirmed = terminalPane(cols: UInt32(natural.cols), rows: UInt32(natural.rows))
  host.update(view, pane: confirmed, connectionRevision: 1)
  #expect(host.requestedSize == nil)
  #expect(view.getTerminal().cols == natural.cols && view.getTerminal().rows == natural.rows)
}

@MainActor @Test func anEmptyFrameAnnouncesNothingUntilItHasARealSize() {
  var resizes: [(String?, Int, Int)] = []
  let host = fittingHost { resizes.append(($0, $1, $2)) }
  let view = TerminalView(frame: .zero)

  host.update(view, pane: terminalPane(cols: 200, rows: 50), connectionRevision: 1)
  #expect(resizes.isEmpty)

  view.frame = CGRect(x: 0, y: 0, width: 640, height: 400)
  host.update(view, pane: terminalPane(cols: 200, rows: 50), connectionRevision: 1)
  #expect(resizes.count == 1)
  #expect(resizes[0].1 == view.getTerminal().cols && resizes[0].2 == view.getTerminal().rows)
}

@Test func theClipboardIsTouchedOnlyWhenAllowedActiveAndVisible() {
  #expect(TerminalClipboardPolicy.accepts(allowed: true, appActive: true, visible: true))
  #expect(!TerminalClipboardPolicy.accepts(allowed: false, appActive: true, visible: true))
  #expect(!TerminalClipboardPolicy.accepts(allowed: true, appActive: false, visible: true))
  #expect(!TerminalClipboardPolicy.accepts(allowed: true, appActive: true, visible: false))
}

@MainActor @Test func programsMayNotCopyUntilThePersonAllowsIt() {
  let preferences = MemoryPreferenceStore()
  let setting = TerminalClipboardPreferences(preferences: preferences)
  #expect(!setting.allowsProgramCopy)
  setting.setAllowsProgramCopy(true)
  #expect(TerminalClipboardPreferences(preferences: preferences).allowsProgramCopy)
  setting.setAllowsProgramCopy(false)
  #expect(!TerminalClipboardPreferences(preferences: preferences).allowsProgramCopy)
}

@MainActor @Test func theCopyNoticeShowsThenHides() async {
  let notice = TerminalCopyNotice(duration: .milliseconds(50))
  #expect(!notice.visible)
  notice.show()
  #expect(notice.visible)
  // Wait for the hide itself: a loaded host can delay it far past any fixed time.
  await notice.hiding?.value
  #expect(!notice.visible)
}

@MainActor @Test func aHostFollowingTheMacSendsNoResizeWhenItsViewChangesSize() {
  let client = EngineClient(socket: "/tmp/sn-render-only/engine.sock")
  var resizes: [(String?, Int, Int)] = []
  let following = TerminalHost(
    client: client, paneId: "pane-a", acceptsInput: true, sizeMode: .followMac,
    resizeTerminal: { resizes.append(($0, $1, $2)) })
  let fitted = TerminalHost(
    client: client, paneId: "pane-b", acceptsInput: true, sizeMode: .fitThisScreen,
    resizeTerminal: { resizes.append(($0, $1, $2)) })
  let view = TerminalView(frame: .zero)

  following.sizeChanged(source: view, newCols: 90, newRows: 30)
  #expect(resizes.isEmpty)

  fitted.sizeChanged(source: view, newCols: 90, newRows: 30)
  #expect(resizes.map(\.0) == ["pane-b"])
  #expect(resizes.map(\.1) == [90])

  // Choosing "Fit to this screen" turns the following host into a sizing one.
  #expect(following.updateSizeMode(.fitThisScreen))
  #expect(!following.updateSizeMode(.fitThisScreen))
  following.sizeChanged(source: view, newCols: 100, newRows: 40)
  #expect(resizes.map(\.0) == ["pane-b", "pane-a"])
}

@MainActor @Test func aProgramCopiesToTheClipboardButNeverReadsIt() {
  let client = EngineClient(socket: "/tmp/sn-render-only/engine.sock")
  var copied: [String] = []
  let host = TerminalHost(
    client: client, acceptsInput: true, writeClipboard: { text, _ in copied.append(text) })
  let view = TerminalView(frame: .zero)

  host.clipboardCopy(source: view, content: Data("ssh-keygen".utf8))
  host.clipboardCopy(source: view, content: Data())
  host.clipboardCopy(source: view, content: Data([0xff, 0xfe]))

  #expect(copied == ["ssh-keygen"])
  #expect(host.clipboardRead(source: view) == nil)
}
