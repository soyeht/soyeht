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
    #expect(trigger.touchCancelled() == .none)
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
    #expect(trigger.touchCancelled() == .stopRepeating)
    // VoiceOver sends only touch-up-inside: sends once without starting repeat.
    #expect(trigger.touchUpInside(arrow) == .stopRepeatingAndFire)
  }
}
