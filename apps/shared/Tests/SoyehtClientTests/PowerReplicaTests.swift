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

/// A client whose helper registration is a fake service that starts as `known`.
@MainActor private func clientWithHelper(
  _ known: PowerHelperStatus, fails: Bool = false
) -> (client: EngineClient, service: FakePowerHelperService) {
  let client = EngineClient(socket: "/tmp/power-replica.sock")
  let service = FakePowerHelperService(known, fails: fails)
  client.power.helper = PowerHelperRegistration(service: service)
  return (client, service)
}

/// A client that answers `settings.set` as the engine does, and a helper that starts as `known`.
/// `before` is what the engine publishes while it answers: its `power.changed` comes first.
@MainActor private func switchedOn(
  _ known: PowerHelperStatus, fails: Bool = false, before: [PowerStatus] = []
) async -> (client: EngineClient, service: FakePowerHelperService) {
  let (client, service) = clientWithHelper(known, fails: fails)
  client.requestStub = { _, params in
    for status in before { client.power.apply(status) }
    return .object(["key": params["key"], "value": params["value"]])
  }
  _ = await client.power.setKeepAwake(true, through: client)
  return (client, service)
}

/// Waits for the calls to the system that the last status started, one of which can start the
/// next.
@MainActor private func settle(_ client: EngineClient) async {
  while let work = client.power.helperWork {
    await work.value
    if client.power.helperWork == work { return }
  }
}

/// The person turns the switch on, and the engine then says the lid needs the helper.
@MainActor private func switchOnThenNeedsApproval(_ client: EngineClient) async {
  _ = await client.power.setKeepAwake(true, through: client)
  client.power.apply(state(.needs_approval))
  await settle(client)
}

@MainActor @Test func theApprovalButtonRegistersWhatTheSystemDoesNotKnowAndOpensSettings() async {
  let (client, service) = clientWithHelper(.notRegistered)
  client.power.apply(state(.needs_approval))
  await settle(client)
  #expect(service.registered == 0, "reading the state registers nothing")
  #expect(service.opened == 0, "showing the note opens nothing")
  #expect(client.power.presentation(connected: true).mode == .needsApproval)

  client.power.requestHelperApproval()
  await settle(client)

  #expect(service.registered == 1)
  #expect(service.opened == 1)
  #expect(client.power.helperNeedsApproval)
}

@MainActor @Test func theApprovalButtonOnlyOpensSettingsForAHelperTheSystemKnows() async {
  let (client, service) = clientWithHelper(.requiresApproval)
  client.power.apply(state(.needs_approval))

  client.power.requestHelperApproval()
  await settle(client)

  #expect(service.registered == 0)
  #expect(service.opened == 1)
}

@MainActor @Test func turningTheSwitchOnRegistersNothingUntilTheEngineSaysTheLidNeedsIt() async {
  let (client, service) = await switchedOn(.notRegistered)
  #expect(service.registered == 0, "the eager registration is gone")

  client.power.apply(state(.needs_approval))
  await settle(client)

  #expect(service.registered == 1)
  #expect(client.power.helperNeedsApproval)
  #expect(client.power.presentation(connected: true).mode == .needsApproval)
  #expect(service.opened == 0, "registering never opens Settings")
}

@MainActor @Test func aRepeatedNeedsApprovalAsksTheSystemOnlyOnce() async {
  let (client, service) = await switchedOn(.notRegistered)

  for _ in 0..<3 {
    client.power.apply(state(.needs_approval))
    await settle(client)
  }

  #expect(service.registered == 1)
}

@MainActor @Test func aRefusedRegistrationIsNotRetriedWhenNeedsApprovalComesAgain() async {
  let (client, service) = await switchedOn(.notRegistered, fails: true)

  for _ in 0..<3 {
    client.power.apply(state(.needs_approval))
    await settle(client)
  }

  #expect(service.registered == 1)
  #expect(!client.power.helperNeedsApproval)
  #expect(client.power.presentation(connected: true).mode == .needsApproval, "the engine's word")
}

@MainActor @Test func aMacWithNoLidNeverRegistersTheHelperOrShowsTheNote() async {
  let (client, service) = await switchedOn(.notRegistered)

  // The engine holds the computer, and with no lid there is nothing to approve.
  for _ in 0..<3 { client.power.apply(state(.held, lidCovered: false)) }
  await settle(client)

  #expect(service.registered == 0)
  #expect(!client.power.helperNeedsApproval)
  let shown = client.power.presentation(connected: true)
  #expect(shown.mode == .on)
  #expect(shown.approval == nil)
}

@MainActor @Test func aWishAlreadyOnWhenTheAppStartsOnlyReadsTheSystemAndNeverRegisters() async {
  for known in [PowerHelperStatus.notRegistered, .requiresApproval, .enabled, .notFound] {
    let (client, service) = clientWithHelper(known)

    client.power.apply(state(.needs_approval))
    client.power.apply(state(.needs_approval))
    await settle(client)

    #expect(service.registered == 0, "\(known)")
    #expect(service.opened == 0, "\(known)")
    #expect(client.power.helperNeedsApproval == (known == .requiresApproval), "\(known)")
    #expect(client.power.presentation(connected: true).mode == .needsApproval, "\(known)")
  }
}

@MainActor @Test func aHelperTheSystemAlreadyKnowsIsNotRegisteredAgain() async {
  for known in [PowerHelperStatus.requiresApproval, .enabled, .notFound] {
    let (client, service) = await switchedOn(known)

    client.power.apply(state(.needs_approval))
    await settle(client)

    #expect(service.registered == 0, "\(known)")
    #expect(client.power.helperNeedsApproval == (known == .requiresApproval), "\(known)")
  }
}

@MainActor @Test func approvingTheHelperOrTurningTheSwitchOffLeavesNothingToApprove() async {
  let (client, service) = await switchedOn(.notRegistered, before: [state(.needs_approval)])
  await settle(client)
  #expect(client.power.helperNeedsApproval)

  client.power.apply(state(.held, lidCovered: true))
  #expect(!client.power.helperNeedsApproval)
  #expect(client.power.presentation(connected: true).mode == .on)

  // The helper was removed later: the engine asks again, and the person's click is what registers.
  client.power.apply(state(.needs_approval))
  await settle(client)
  #expect(service.registered == 1, "the switch is not armed any more")
  client.power.apply(state(.off, asked: false))
  #expect(!client.power.helperNeedsApproval)
}

@MainActor @Test func aNeedsApprovalThatCameBeforeTheEnginesReplyStillRegistersTheHelper() async {
  // The engine says nothing again until the state changes, and it said this before the reply.
  let (client, service) = await switchedOn(.notRegistered, before: [state(.needs_approval)])
  await settle(client)

  #expect(service.registered == 1)
  #expect(client.power.helperNeedsApproval)
}

@MainActor @Test func aCoveredLidTheEnginePublishedBeforeItsReplyLeavesTheSwitchDisarmed() async {
  let (client, service) = await switchedOn(
    .notRegistered, before: [state(.held, lidCovered: true)])

  // The helper is removed later: the engine asks again, and nothing registers without a click.
  client.power.apply(state(.needs_approval))
  await settle(client)

  #expect(service.registered == 0)
  #expect(client.power.presentation(connected: true).mode == .needsApproval)
}

@MainActor @Test func theApprovalButtonOpensNothingWhenTheWishWentOffWhileItRegistered() async {
  let (client, service) = clientWithHelper(.notRegistered)
  client.power.apply(state(.needs_approval))
  await settle(client)

  client.power.requestHelperApproval()
  client.power.apply(state(.off, asked: false))
  await settle(client)

  #expect(service.opened == 0)
}

@MainActor @Test func aWishThatWentOffRegistersNothingEvenIfTheStateWasNeedsApproval() async {
  let (client, service) = await switchedOn(.notRegistered)

  client.power.apply(state(.needs_approval, asked: false))
  await settle(client)

  #expect(service.registered == 0)
  #expect(!client.power.helperNeedsApproval)
}

@MainActor @Test func aStatusOlderThanTheSwitchDoesNotDisarmTheRegistration() async {
  let (client, service) = clientWithHelper(.notRegistered)
  client.requestStub = { _, params in
    // While the engine answers, a status from before the wish arrives.
    client.power.apply(state(.off, asked: false))
    return .object(["key": params["key"], "value": params["value"]])
  }

  await switchOnThenNeedsApproval(client)

  #expect(service.registered == 1)
}

@MainActor @Test func theHelperIsNotRegisteredBeforeTheEngineTakesTheWish() async {
  let (client, service) = clientWithHelper(.notRegistered)
  client.requestStub = { _, _ in
    throw ClientFailure.remote(ErrorKind.internal_error.rawValue, "no")
  }

  await switchOnThenNeedsApproval(client)

  #expect(service.registered == 0)
}

@MainActor @Test func withoutARegistrationNothingIsRegisteredOrOpened() async {
  let client = EngineClient(socket: "/tmp/power-replica.sock")

  client.power.requestHelperApproval()
  client.power.apply(state(.needs_approval))
  await settle(client)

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

@MainActor @Test func aSetOvertakenByASettingsChangedOffDoesNotRestoreOnOrArmTheHelper() async {
  let (client, service) = clientWithHelper(.notRegistered)
  client.power.apply(state(.off, asked: false))
  client.requestStub = { _, params in
    for (id, wish) in [("1", true), ("2", false)] {
      client.applySettingsChanged(
        SettingsChangedEvent(
          eventId: id, at: "2026-12-18T00:00:00Z", key: Setting.powerKeepAwake,
          value: .bool(wish)))
    }
    return .object(["key": params["key"], "value": params["value"]])
  }

  _ = await client.power.setKeepAwake(true, through: client)

  #expect(client.power.status?.keepAwake == false)
  #expect(!client.power.presentation(connected: true).isAsked)

  client.power.apply(state(.needs_approval))
  await settle(client)
  #expect(service.registered == 0)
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

@MainActor @Test func aFloorEventHeardDuringLoadIsNotOverwrittenByTheOlderReply() async {
  let client = EngineClient(socket: "/tmp/power-replica.sock")
  let newer = Setting.powerBatteryFloorPercentChoices[3]
  let older = Setting.powerBatteryFloorPercentChoices[0]
  client.requestStub = { method, params in
    switch method {
    case .powerStatus: return statusValue(.off, asked: false)
    case .settingsGet:
      client.applySettingsChanged(
        SettingsChangedEvent(
          eventId: "1", at: "2026-12-18T00:00:00Z", key: Setting.powerBatteryFloorPercent,
          value: .integer(Int64(newer))))
      return .object(["key": params["key"], "value": .integer(Int64(older))])
    default: throw ClientFailure.invalidFrame
    }
  }

  await client.power.load(through: client)

  #expect(client.power.batteryFloorPercent == newer)
}

@MainActor @Test func anOlderFloorAnswerDoesNotOverwriteANewerChoiceOrEvent() async {
  let client = EngineClient(socket: "/tmp/power-replica.sock")
  let first = Setting.powerBatteryFloorPercentChoices[3]
  let second = Setting.powerBatteryFloorPercentChoices[1]
  var firstContinuation: CheckedContinuation<JsonValue, Error>?
  client.requestStub = { _, params in
    if params["value"] == .integer(Int64(first)) {
      return try await withCheckedThrowingContinuation { firstContinuation = $0 }
    }
    return .object(["key": params["key"], "value": params["value"]])
  }

  let slow = Task { await client.power.setBatteryFloor(first, through: client) }
  while firstContinuation == nil { await Task.yield() }

  _ = await client.power.setBatteryFloor(second, through: client)
  #expect(client.power.batteryFloorPercent == second)

  firstContinuation?.resume(
    returning: .object([
      "key": .string(Setting.powerBatteryFloorPercent), "value": .integer(Int64(first)),
    ]))
  _ = await slow.value

  #expect(client.power.batteryFloorPercent == second)
}

@MainActor @Test func anOlderSwitchAfterDisconnectDoesNotClearANewerPendingSwitch() async {
  for resets in [false, true] {
    let client = EngineClient(socket: "/tmp/power-replica.sock")
    client.power.apply(state(.off, asked: false))
    var firstContinuation: CheckedContinuation<JsonValue, Error>?
    var secondContinuation: CheckedContinuation<JsonValue, Error>?
    client.requestStub = { _, params in
      try await withCheckedThrowingContinuation { continuation in
        if params["value"] == .bool(true) {
          firstContinuation = continuation
        } else {
          secondContinuation = continuation
        }
      }
    }

    let first = Task { await client.power.setKeepAwake(true, through: client) }
    while firstContinuation == nil { await Task.yield() }
    if resets {
      client.power.reset()
      client.power.apply(state(.held, asked: true))
    } else {
      client.power.cancelInFlight()
    }

    let second = Task { await client.power.setKeepAwake(false, through: client) }
    while secondContinuation == nil { await Task.yield() }
    firstContinuation?.resume(
      returning: .object(["key": .string(Setting.powerKeepAwake), "value": .bool(true)]))
    _ = await first.value

    #expect(client.power.pendingKeepAwake == false)
    let shown = client.power.presentation(connected: true)
    #expect(shown.isPending && !shown.canChange)

    secondContinuation?.resume(
      returning: .object(["key": .string(Setting.powerKeepAwake), "value": .bool(false)]))
    _ = await second.value
    #expect(client.power.pendingKeepAwake == nil)
  }
}
