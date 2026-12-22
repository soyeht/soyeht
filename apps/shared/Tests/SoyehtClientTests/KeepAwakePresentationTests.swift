import SoyehtProtocol
import Testing

@testable import SoyehtClient

private func status(
  _ state: PowerState, asked: Bool = true, reason: PowerPauseReason? = nil,
  lidCovered: Bool = false, battery: UInt32? = nil, releaseAt: String? = nil
) -> PowerStatus {
  PowerStatus(
    keepAwake: asked, state: state, pausedReason: reason, releaseAt: releaseAt,
    lidCovered: lidCovered, batteryPercent: battery)
}

private func presentation(
  _ status: PowerStatus?, floor: Int = PowerReplica.defaultBatteryFloorPercent,
  pending: Bool? = nil, needsApproval: Bool = false, connected: Bool = true
) -> KeepAwakePresentation {
  KeepAwakePresentation(
    status: status, floorPercent: floor, pendingKeepAwake: pending,
    helperNeedsApproval: needsApproval, connected: connected)
}

@Test func offIsAQuietSwitchThatCanBeTurnedOn() {
  let shown = presentation(status(.off, asked: false))

  #expect(shown.mode == .off)
  #expect(shown.tone == .quiet)
  #expect(!shown.isOn && !shown.isAsked)
  #expect(shown.statusLine == nil && shown.lidNote == nil && shown.approval == nil)
  #expect(shown.canChange && shown.canChooseFloor)
  #expect(shown.title == ClientPolicy.keepAwakeTitle)
  #expect(shown.summary == ClientPolicy.keepAwakeHelp)
}

@Test func heldReadsOnAndSaysTheLidIsNotCoveredUntilItIs() {
  let uncovered = presentation(status(.held))
  #expect(uncovered.mode == .on && uncovered.isOn && uncovered.isAsked)
  #expect(uncovered.tone == .active)
  #expect(uncovered.lidNote == ClientPolicy.keepAwakeLidNote)
  #expect(uncovered.summary == ClientPolicy.keepAwakeLidNote)

  let covered = presentation(status(.held, lidCovered: true))
  #expect(covered.mode == .on && covered.isOn)
  #expect(covered.lidNote == nil)
  #expect(covered.batteryNote == nil)
}

@Test func aClosedLidOnABatteryAddsTheBatteryNote() {
  let onBattery = presentation(status(.held, lidCovered: true, battery: 64))
  #expect(onBattery.batteryNote == ClientPolicy.keepAwakeBatteryNote)
  #expect(onBattery.lidNote == nil)

  let notCovered = presentation(status(.held, lidCovered: false, battery: 64))
  #expect(notCovered.batteryNote == nil)
}

@Test func pausedByTheFloorSaysTheFloorAndStaysAsked() {
  let shown = presentation(
    status(.paused, reason: .battery_floor, battery: 19), floor: 20)

  #expect(shown.mode == .paused)
  #expect(shown.tone == .warning)
  #expect(!shown.isOn)
  #expect(shown.isAsked)
  #expect(shown.canChange)
  #expect(
    shown.statusLine
      == ClientPolicy.keepAwakePausedFloor.replacingOccurrences(of: "{percent}", with: "20"))
  #expect(shown.statusLine?.contains("{percent}") == false)
  #expect(shown.lidNote == nil)
}

@Test func keptWithNoAgentAtWorkSaysUntilWhenAndAHeldLockWithoutATimeSaysNothing() throws {
  let at = "2026-01-01T12:34:00.000Z"
  let time = try #require(UsageTimestamp.date(from: at)).formatted(date: .omitted, time: .shortened)
  let line = ClientPolicy.keepAwakeStaysUntil.replacingOccurrences(of: "{time}", with: time)
  for state in [PowerState.held, .needs_approval] {
    #expect(presentation(status(state, releaseAt: at)).releaseLine == line)
  }
  #expect(presentation(status(.held)).releaseLine == nil)
}

@Test func pausedWithNoAgentAtWorkIsQuietAndSaysSo() {
  let shown = presentation(status(.paused, reason: .no_agent_working))

  #expect(shown.mode == .paused)
  #expect(shown.tone == .quiet)
  #expect(shown.statusLine == ClientPolicy.keepAwakeAgentIdle)
}

@Test func pausedByNeverOnBatterySaysItRunsOnBattery() {
  let shown = presentation(status(.paused, reason: .battery_only, battery: 90))

  #expect(shown.mode == .paused)
  #expect(shown.statusLine == ClientPolicy.keepAwakePausedBatteryOnly)
}

@Test func anUnsupportedComputerSaysSoAndOffersNothingToTurnOn() {
  let shown = presentation(status(.unsupported, asked: false))

  #expect(shown.mode == .unsupported)
  #expect(!shown.isOn)
  #expect(shown.statusLine == ClientPolicy.keepAwakeUnsupported)
  #expect(!shown.canChange && !shown.canChooseFloor)
}

@Test func aWishAnUnsupportedComputerCannotKeepCanStillBeTurnedOff() {
  let shown = presentation(status(.unsupported, asked: true))

  #expect(shown.mode == .unsupported)
  #expect(shown.isAsked && shown.canChange)
  #expect(!shown.canChooseFloor)
}

@Test func aFailedLockSaysSoAndCanStillBeTurnedOff() {
  let shown = presentation(status(.failed))

  #expect(shown.mode == .failed)
  #expect(shown.tone == .warning)
  #expect(!shown.isOn && shown.isAsked)
  #expect(shown.statusLine == ClientPolicy.keepAwakeFailed)
  #expect(shown.canChange)
}

@Test func theHelperWaitingForApprovalReplacesTheLidNoteWithTheApprovalButton() {
  let shown = presentation(status(.held), needsApproval: true)

  #expect(shown.mode == .needsApproval)
  #expect(shown.tone == .warning)
  #expect(shown.isOn)
  #expect(shown.lidNote == nil)
  #expect(shown.approval?.text == ClientPolicy.keepAwakeNeedsApproval)
  #expect(shown.approval?.buttonTitle == ClientPolicy.keepAwakeApprove)
  #expect(shown.summary == ClientPolicy.keepAwakeNeedsApproval)
}

@Test func approvalMattersOnlyWhileHeldWithAnUncoveredLid() {
  #expect(presentation(status(.off, asked: false), needsApproval: true).approval == nil)
  #expect(presentation(status(.held, lidCovered: true), needsApproval: true).mode == .on)
  let paused = presentation(status(.paused, reason: .battery_floor), needsApproval: true)
  #expect(paused.mode == .paused)
}

@Test func nothingIsOfferedWithoutAConnectionOrAStatus() {
  #expect(presentation(nil).mode == .unavailable)
  #expect(presentation(status(.held), connected: false).mode == .unavailable)
  #expect(!presentation(nil).canChange && !presentation(nil).canChooseFloor)
  #expect(presentation(nil).statusLine == nil)
}

@Test func aStateALaterEngineSendsIsConnectedAndTheSwitchStillWorks() {
  let shown = presentation(status(.unknown("later")))

  #expect(shown.mode == .off)
  #expect(shown.statusLine == nil)
  #expect(shown.canChange && shown.canChooseFloor)
}

@Test func theSwitchShowsTheWishWhileTheEngineHasNotAnswered() {
  let turningOn = presentation(status(.off, asked: false), pending: true)
  #expect(turningOn.isAsked && turningOn.isPending)
  #expect(!turningOn.isOn)
  #expect(!turningOn.canChange)
  #expect(turningOn.canChooseFloor)

  let turningOff = presentation(status(.held), pending: false)
  #expect(!turningOff.isAsked && turningOff.isPending)
  #expect(turningOff.isOn)
}

@Test func theFloorChoicesAreTheContractsAndTheLargestIsNeverOnBattery() {
  let shown = presentation(status(.held), floor: 30)

  #expect(shown.floorChoices.map(\.percent) == Setting.powerBatteryFloorPercentChoices)
  #expect(shown.floorChoices.filter(\.isSelected).map(\.percent) == [30])
  #expect(shown.floorTitle == ClientPolicy.keepAwakeBatteryFloorTitle)
  #expect(shown.floorChoices.first?.title == "\(Setting.powerBatteryFloorPercentChoices[0])%")
  #expect(shown.floorChoices.last?.title == ClientPolicy.keepAwakeBatteryFloorOnly)
}

@Test func theDefaultFloorIsTheContractsDefault() {
  let shown = presentation(status(.off, asked: false))
  let chosen = shown.floorChoices.filter(\.isSelected)

  let contractDefault = Setting.defaultValue(for: Setting.powerBatteryFloorPercent)?.int
  #expect(chosen.map(\.percent) == [contractDefault])
  #expect(chosen.count == 1)
}

@Test func everyModeHasAnIconAndTheOnesThatAreOnShareTheFilledOne() {
  let held = presentation(status(.held))
  let approval = presentation(status(.held), needsApproval: true)
  let off = presentation(status(.off, asked: false))
  let paused = presentation(status(.paused, reason: .battery_floor))
  let failed = presentation(status(.failed))

  #expect(held.symbol == approval.symbol)
  #expect(held.symbol != off.symbol)
  #expect(Set([held.symbol, off.symbol, paused.symbol, failed.symbol]).count == 4)
}

@Test func theEnginesNeedsApprovalStateAsksForTheApprovalWhateverTheMacSays() {
  let shown = presentation(status(.needs_approval))

  #expect(shown.mode == .needsApproval && shown.isOn && shown.isAsked)
  #expect(shown.tone == .warning)
  #expect(shown.approval?.text == ClientPolicy.keepAwakeNeedsApproval)
  #expect(shown.approval?.buttonTitle == ClientPolicy.keepAwakeApprove)
  #expect(shown.lidNote == nil)
  #expect(presentation(status(.needs_approval), connected: false).mode == .unavailable)
}
