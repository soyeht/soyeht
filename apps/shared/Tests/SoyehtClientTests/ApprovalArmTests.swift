import SoyehtProtocol
import Testing

@testable import SoyehtClient

private let armingDelay = Duration.milliseconds(ClientPolicy.approvalArmsMs)

@Test func pressBeforeCardAppearsIsIgnored() {
  var arm = ApprovalArm()
  let taken = arm.take(at: .now)
  #expect(!taken)
  #expect(!arm.isAnswering)
}

@Test func pressBeforeArmingDelayIsIgnoredThenAccepted() {
  let start = ContinuousClock.now
  var arm = ApprovalArm()
  arm.appear(at: start)

  let atStart = arm.take(at: start)
  let justBefore = arm.take(at: start + armingDelay - .milliseconds(1))
  #expect(!atStart)
  #expect(!justBefore)
  #expect(!arm.isAnswering)

  let atArming = arm.take(at: start + armingDelay)
  #expect(atArming)
  #expect(arm.isAnswering)
}

@Test func redrawDoesNotRestartArmingDelay() {
  let start = ContinuousClock.now
  var arm = ApprovalArm()
  arm.appear(at: start)
  arm.appear(at: start + armingDelay - .milliseconds(50))

  let taken = arm.take(at: start + armingDelay)
  #expect(taken)
}

@Test func secondPressIsIgnoredUntilReleased() {
  let start = ContinuousClock.now
  var arm = ApprovalArm()
  arm.appear(at: start)

  let first = arm.take(at: start + armingDelay)
  let second = arm.take(at: start + armingDelay + .seconds(5))
  #expect(first)
  #expect(!second)

  arm.release()
  #expect(!arm.isAnswering)
  let afterRelease = arm.take(at: start + armingDelay + .seconds(5))
  #expect(afterRelease)
}

@Test func returningToCardArmsAnew() {
  let start = ContinuousClock.now
  var arm = ApprovalArm()
  arm.appear(at: start)
  arm.disappear()

  let returned = start + .seconds(2)
  arm.appear(at: returned)
  let tooEarly = arm.take(at: returned + armingDelay - .milliseconds(1))
  let armed = arm.take(at: returned + armingDelay)
  #expect(!tooEarly)
  #expect(armed)
}

@Test func replacementCardStartsUnarmed() {
  let start = ContinuousClock.now
  var first = ApprovalArm()
  first.appear(at: start)
  let firstTaken = first.take(at: start + armingDelay)
  #expect(firstTaken)

  var next = ApprovalArm()
  let replaced = start + armingDelay + .milliseconds(10)
  next.appear(at: replaced)
  let doubleClick = next.take(at: replaced + .milliseconds(50))
  let armed = next.take(at: replaced + armingDelay)
  #expect(!doubleClick)
  #expect(armed)
}
