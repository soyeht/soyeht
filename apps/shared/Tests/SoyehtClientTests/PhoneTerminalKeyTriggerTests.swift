import Testing

@testable import SoyehtClient

private func key(_ id: String) throws -> PhoneTerminalKey {
  try #require(PhoneTerminalKey.all.first { $0.id == id })
}

@Test func nonRepeatingKeysWaitForTouchUpInsideAndIgnoreScrollCancels() throws {
  var trigger = PhoneTerminalKeyTrigger()
  for id in ["escape", "control", "tab", "tilde", "dismiss"] {
    let target = try key(id)
    #expect(!target.repeats)
    // Normal tap: nothing on touch-down, fires once on touch-up-inside.
    #expect(trigger.touchDown(target) == .none)
    #expect(trigger.touchUpInside(target) == .fire)
    // Scroll drag cancels after touch-down: never fires.
    #expect(trigger.touchDown(target) == .none)
    #expect(trigger.touchCancelled(target) == .none)
    // VoiceOver sends only touch-up-inside: fires once.
    #expect(trigger.touchUpInside(target) == .fire)
  }
}

@Test func arrowKeysRepeatWhenHeldAndSendOncePerPressOrVoiceOverActivation() throws {
  var trigger = PhoneTerminalKeyTrigger()
  for id in ["left", "down", "up", "right"] {
    let arrow = try key(id)
    #expect(arrow.repeats)
    // Normal tap or hold: fires and starts repeat on touch-down; release stops without a second
    // send.
    #expect(trigger.touchDown(arrow) == .fireAndRepeat)
    #expect(trigger.touchUpInside(arrow) == .stopRepeating)
    // Drag off or cancel stops repeating.
    #expect(trigger.touchDown(arrow) == .fireAndRepeat)
    #expect(trigger.touchCancelled(arrow) == .stopRepeating)
    // VoiceOver sends only touch-up-inside: sends once without starting repeat.
    #expect(trigger.touchUpInside(arrow) == .stopRepeatingAndFire)
  }
}

@Test func overlappingArrowPressesNeverDoubleFireOrCancelTheHeldRepeat() throws {
  var trigger = PhoneTerminalKeyTrigger()
  let left = try key("left")
  let right = try key("right")

  // Hold left, press right, lift left first: right keeps repeating and left does not refire.
  #expect(trigger.touchDown(left) == .fireAndRepeat)
  #expect(trigger.touchDown(right) == .fireAndRepeat)
  #expect(trigger.touchUpInside(left) == .none)
  #expect(trigger.touchUpInside(right) == .stopRepeating)

  // Reverse release order: lifting right stops repeating, lifting left does not refire.
  #expect(trigger.touchDown(left) == .fireAndRepeat)
  #expect(trigger.touchDown(right) == .fireAndRepeat)
  #expect(trigger.touchUpInside(right) == .stopRepeating)
  #expect(trigger.touchUpInside(left) == .none)

  // Cancelling a non-active held key keeps the active key repeating.
  #expect(trigger.touchDown(left) == .fireAndRepeat)
  #expect(trigger.touchDown(right) == .fireAndRepeat)
  #expect(trigger.touchCancelled(left) == .none)
  #expect(trigger.touchUpInside(right) == .stopRepeating)

  // Reset drops held state so a later VoiceOver activation still fires.
  #expect(trigger.touchDown(left) == .fireAndRepeat)
  trigger.reset()
  #expect(trigger.touchUpInside(left) == .stopRepeatingAndFire)
}
