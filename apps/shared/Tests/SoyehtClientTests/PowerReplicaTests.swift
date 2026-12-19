import SoyehtProtocol
import Testing

@testable import SoyehtClient

private func held(asked: Bool = true) -> JsonValue {
  .object([
    "keepAwake": .bool(asked), "state": .string("held"), "lidCovered": .bool(false),
  ])
}

@MainActor @Test func theReplicaStartsWithTheContractsFloorAndNoStatus() {
  let client = EngineClient(socket: "/tmp/power-replica.sock")

  #expect(client.power.status == nil)
  #expect(
    client.power.batteryFloorPercent
      == Setting.defaultValue(for: Setting.powerBatteryFloorPercent)?.int)
  #expect(client.power.presentation(connected: true).mode == .unavailable)
}

@MainActor @Test func aPowerChangedEventReplacesTheStatus() throws {
  let client = EngineClient(socket: "/tmp/power-replica.sock")

  try client.receive(
    message: .object([
      "jsonrpc": .string("2.0"), "method": .string(EventName.powerChanged.rawValue),
      "params": held(),
    ]))

  #expect(client.power.status?.state == .held)
  #expect(client.power.presentation(connected: true).mode == .on)
}

@MainActor @Test func aSettingsChangedEventMovesTheFloorOnlyToAChoiceOfTheContract() {
  let client = EngineClient(socket: "/tmp/power-replica.sock")
  let choice = Setting.powerBatteryFloorPercentChoices[2]

  client.applySettingsChanged(
    SettingsChangedEvent(
      eventId: "1", at: "2026-12-17T00:00:00Z", key: Setting.powerBatteryFloorPercent,
      value: .integer(Int64(choice))))
  #expect(client.power.batteryFloorPercent == choice)

  client.applySettingsChanged(
    SettingsChangedEvent(
      eventId: "2", at: "2026-12-17T00:00:00Z", key: Setting.powerBatteryFloorPercent,
      value: .integer(7)))
  #expect(client.power.batteryFloorPercent == choice)
}

@MainActor @Test func turningTheSwitchOnSendsTheSettingAndShowsItPendingUntilTheAnswer() async {
  let client = EngineClient(socket: "/tmp/power-replica.sock")
  var sent: [(RequestMethod, JsonValue)] = []
  var pendingDuring: Bool?
  client.requestStub = { method, params in
    sent.append((method, params))
    pendingDuring = client.power.pendingKeepAwake
    return .object(["key": params["key"], "value": params["value"]])
  }

  let taken = await client.power.setKeepAwake(true, through: client)

  #expect(taken)
  #expect(sent.map(\.0) == [.settingsSet])
  #expect(sent.first?.1["key"].string == Setting.powerKeepAwake)
  #expect(sent.first?.1["value"] == .bool(true))
  #expect(pendingDuring == true)
  #expect(client.power.pendingKeepAwake == nil)
}

@MainActor @Test func aRefusedSwitchShowsTheFailureTextAndClearsThePendingWish() async {
  let client = EngineClient(socket: "/tmp/power-replica.sock")
  client.requestStub = { _, _ in
    throw ClientFailure.remote(ErrorKind.internal_error.rawValue, "no")
  }

  let taken = await client.power.setKeepAwake(true, through: client)

  #expect(!taken)
  #expect(client.problem == ClientPolicy.keepAwakeFailed)
  #expect(client.power.pendingKeepAwake == nil)
}

@MainActor @Test func choosingAFloorSendsItAndKeepsItWhenTheEngineAnswers() async {
  let client = EngineClient(socket: "/tmp/power-replica.sock")
  let choice = Setting.powerBatteryFloorPercentChoices[3]
  var value: JsonValue?
  client.requestStub = { _, params in
    value = params["value"]
    return .object(["key": params["key"], "value": params["value"]])
  }

  let taken = await client.power.setBatteryFloor(choice, through: client)

  #expect(taken)
  #expect(value == .integer(Int64(choice)))
  #expect(client.power.batteryFloorPercent == choice)
}

@MainActor @Test func aFloorTheContractDoesNotOfferIsNeverSent() async {
  let client = EngineClient(socket: "/tmp/power-replica.sock")
  var calls = 0
  client.requestStub = { _, _ in
    calls += 1
    return .null
  }

  let taken = await client.power.setBatteryFloor(7, through: client)

  #expect(!taken)
  #expect(calls == 0)
}

private func state(
  _ state: PowerState, asked: Bool = true, lidCovered: Bool = false
) -> PowerStatus {
  PowerStatus(keepAwake: asked, state: state, lidCovered: lidCovered)
}

@MainActor @Test func theApprovalButtonOpensSettingsOnlyWhenPressed() {
  let client = EngineClient(socket: "/tmp/power-replica.sock")
  let service = FakePowerHelperService(.requiresApproval)
  client.power.helper = PowerHelperRegistration(service: service)
  client.power.registerHelper()
  client.power.apply(state(.held))

  let shown = client.power.presentation(connected: true)

  #expect(shown.mode == .needsApproval)
  #expect(service.opened == 0, "showing the note opens nothing")
  client.power.requestHelperApproval()
  #expect(service.opened == 1)
}

@MainActor @Test func theHelperIsRegisteredOnlyWhenTheSwitchIsTurnedOn() async {
  let client = EngineClient(socket: "/tmp/power-replica.sock")
  let service = FakePowerHelperService(.notRegistered)
  client.power.helper = PowerHelperRegistration(service: service)
  client.requestStub = { _, params in .object(["key": params["key"], "value": params["value"]]) }

  _ = await client.power.setKeepAwake(false, through: client)
  #expect(service.registered == 0)
  _ = await client.power.setKeepAwake(true, through: client)
  #expect(service.registered == 1)
  #expect(client.power.helperNeedsApproval)
  _ = await client.power.setBatteryFloor(
    Setting.powerBatteryFloorPercentChoices[0], through: client)
  #expect(service.registered == 1)
  #expect(service.opened == 0, "registering never opens Settings")
}

@MainActor @Test func theEngineSayingTheLidNeedsApprovalRegistersTheHelperOnce() {
  let client = EngineClient(socket: "/tmp/power-replica.sock")
  let service = FakePowerHelperService(.notRegistered)
  client.power.helper = PowerHelperRegistration(service: service)

  client.power.apply(state(.needs_approval))
  #expect(service.registered == 1)
  #expect(client.power.helperNeedsApproval)
  // Every minute the engine says it again: the system is not asked again.
  client.power.apply(state(.needs_approval))
  client.power.apply(state(.needs_approval))
  #expect(service.registered == 1)
  #expect(client.power.presentation(connected: true).mode == .needsApproval)
  #expect(service.opened == 0)
}

@MainActor @Test func aHelperTheSystemAlreadyKnowsIsNotRegisteredAgainAndWaitsOnlyWhenItDoes() {
  for known in [PowerHelperStatus.requiresApproval, .enabled, .notFound] {
    let client = EngineClient(socket: "/tmp/power-replica.sock")
    let service = FakePowerHelperService(known)
    client.power.helper = PowerHelperRegistration(service: service)

    client.power.apply(state(.needs_approval))

    #expect(service.registered == 0, "\(known)")
    #expect(client.power.helperNeedsApproval == (known == .requiresApproval), "\(known)")
  }
}

@MainActor @Test func approvingTheHelperOrTurningTheSwitchOffLeavesNothingToApprove() {
  let client = EngineClient(socket: "/tmp/power-replica.sock")
  let service = FakePowerHelperService(.notRegistered)
  client.power.helper = PowerHelperRegistration(service: service)
  client.power.apply(state(.needs_approval))
  #expect(client.power.helperNeedsApproval)

  client.power.apply(state(.held, lidCovered: true))
  #expect(!client.power.helperNeedsApproval)
  #expect(client.power.presentation(connected: true).mode == .on)

  // The lid is covered no more (the person removed the helper): the engine asks again, and so
  // does the registration.
  client.power.apply(state(.needs_approval))
  #expect(service.registered == 1, "the helper was registered and the system remembers it")
  client.power.apply(state(.off, asked: false))
  #expect(!client.power.helperNeedsApproval)
}

@MainActor @Test func aWishThatWentOffRegistersNothingEvenIfTheStateWasNeedsApproval() {
  let client = EngineClient(socket: "/tmp/power-replica.sock")
  let service = FakePowerHelperService(.notRegistered)
  client.power.helper = PowerHelperRegistration(service: service)

  client.power.apply(state(.needs_approval, asked: false))

  #expect(service.registered == 0)
  #expect(!client.power.helperNeedsApproval)
}

@MainActor @Test func withoutARegistrationNothingIsRegisteredOrOpened() {
  let client = EngineClient(socket: "/tmp/power-replica.sock")

  client.power.registerHelper()
  client.power.requestHelperApproval()
  client.power.apply(state(.needs_approval))

  #expect(!client.power.helperNeedsApproval)
  #expect(client.power.presentation(connected: true).mode == .needsApproval)
}

@MainActor @Test func aPairedDeviceForgetsThePowerStateOnDisconnect() {
  let client = EngineClient(socket: "/tmp/power-replica.sock")
  client.power.apply(PowerStatus(keepAwake: true, state: .held, lidCovered: true))

  client.power.reset()

  #expect(client.power.status == nil)
  #expect(client.power.pendingKeepAwake == nil)
}

private func event(_ status: JsonValue) -> JsonValue {
  .object([
    "jsonrpc": .string("2.0"), "method": .string(EventName.powerChanged.rawValue),
    "params": status,
  ])
}

private func statusValue(_ state: PowerState, asked: Bool) -> JsonValue {
  .object([
    "keepAwake": .bool(asked), "state": .string(state.rawValue), "lidCovered": .bool(false),
  ])
}

@MainActor @Test func anEventAppliedWhileTheFloorIsReadSurvivesTheLoad() async throws {
  let client = EngineClient(socket: "/tmp/power-replica.sock")
  client.requestStub = { method, params in
    switch method {
    case .powerStatus: return statusValue(.off, asked: false)
    case .settingsGet:
      try client.receive(message: event(statusValue(.held, asked: true)))
      return .object(["key": params["key"], "value": .integer(30)])
    default: throw ClientFailure.invalidFrame
    }
  }

  await client.power.load(through: client)

  #expect(client.power.status?.state == .held)
  #expect(client.power.status?.keepAwake == true)
  #expect(client.power.batteryFloorPercent == 30)
}

@MainActor @Test func anEventAppliedWhileTheStatusIsReadIsNotOverwrittenByTheOlderReply()
  async throws
{
  let client = EngineClient(socket: "/tmp/power-replica.sock")
  client.requestStub = { method, params in
    switch method {
    case .powerStatus:
      try client.receive(message: event(statusValue(.held, asked: true)))
      return statusValue(.off, asked: false)
    case .settingsGet: return .object(["key": params["key"], "value": .integer(20)])
    default: throw ClientFailure.invalidFrame
    }
  }

  await client.power.load(through: client)

  #expect(client.power.status?.state == .held)
}

@MainActor @Test func theStatusIsAppliedAsSoonAsItIsReadEvenWhenTheFloorFails() async {
  let client = EngineClient(socket: "/tmp/power-replica.sock")
  client.requestStub = { method, _ in
    if method == .powerStatus { return statusValue(.paused, asked: true) }
    throw ClientFailure.timeout
  }

  await client.power.load(through: client)

  #expect(client.power.status?.state == .paused)
}

@MainActor @Test func aSettingsChangedForTheSwitchMovesTheWishAndKeepsTheState() {
  let client = EngineClient(socket: "/tmp/power-replica.sock")
  client.power.apply(PowerStatus(keepAwake: false, state: .off, lidCovered: false))

  client.applySettingsChanged(
    SettingsChangedEvent(
      eventId: "1", at: "2026-12-18T00:00:00Z", key: Setting.powerKeepAwake, value: .bool(true)))

  #expect(client.power.status?.keepAwake == true)
  #expect(client.power.status?.state == .off)
}

/// Turns the switch on against an engine that answers with the value it was given; `during`
/// runs while the engine is answering.
@MainActor private func keepAwakeAfterASet(
  during: (@MainActor @Sendable (PowerReplica) -> Void)? = nil
) async -> Bool? {
  let client = EngineClient(socket: "/tmp/power-replica.sock")
  client.power.apply(PowerStatus(keepAwake: false, state: .off, lidCovered: false))
  client.requestStub = { [power = client.power] _, params in
    if let during { await MainActor.run { during(power) } }
    return .object(["key": params["key"], "value": params["value"]])
  }
  _ = await client.power.setKeepAwake(true, through: client)
  return client.power.status?.keepAwake
}

@MainActor @Test func aSuccessfulSetMovesTheWishWithoutWaitingForAnEvent() async {
  #expect(await keepAwakeAfterASet() == true)
}

@MainActor @Test func aSetAnsweredAfterANewerEventDoesNotOverwriteIt() async {
  let wish = await keepAwakeAfterASet { power in
    power.apply(PowerStatus(keepAwake: false, state: .off, lidCovered: false))
  }

  #expect(wish == false)
}

@MainActor @Test func aConnectionThatWentAwayDuringASetIsNotShownAsARefusal() async {
  let client = EngineClient(socket: "/tmp/power-replica.sock")
  // Connected, so `mutation` does not wait through the reconnect delays for a link that is up.
  client.connected = true
  client.requestStub = { _, _ in throw ClientFailure.disconnected }

  let taken = await client.power.setKeepAwake(true, through: client)
  let floorTaken = await client.power.setBatteryFloor(
    Setting.powerBatteryFloorPercentChoices[0], through: client)

  #expect(!taken && !floorTaken)
  #expect(client.problem == nil)
  #expect(client.power.pendingKeepAwake == nil)
}
