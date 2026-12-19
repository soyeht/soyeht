import Testing

@testable import SoyehtClient

@Test func theFirstBalloonOpensOnlyAfterTheDelayAndOnlyIfThePointerIsStillThere() {
  var hover = UsageHover()
  #expect(hover.entered(.claude) == .openAfterDelay)
  #expect(hover.shown == nil)
  hover.openElapsed(on: .claude)
  #expect(hover.shown == .claude)

  var passing = UsageHover()
  #expect(passing.entered(.codex) == .openAfterDelay)
  #expect(passing.left(.codex) == .none)
  passing.openElapsed(on: .codex)
  #expect(passing.shown == nil, "the pointer left before the delay ended")
}

@Test func movingToAnotherRingSwapsAnOpenBalloonAtOnce() {
  var hover = UsageHover()
  _ = hover.entered(.claude)
  hover.openElapsed(on: .claude)
  // The pointer leaves one ring, then enters the next within the grace.
  #expect(hover.left(.claude) == .closeAfterGrace)
  #expect(hover.shown == .claude)
  #expect(hover.entered(.opencode) == .none)
  #expect(hover.shown == .opencode)
  hover.graceElapsed()
  #expect(hover.shown == .opencode, "the grace of the ring that was left closes nothing")
}

@Test func theBalloonClosesWhenThePointerLeavesTheRing() {
  var hover = UsageHover()
  _ = hover.entered(.opencode)
  hover.openElapsed(on: .opencode)
  #expect(hover.left(.opencode) == .closeAfterGrace)
  hover.graceElapsed()
  #expect(hover.shown == nil)
}

@Test func aLateReportThatThePointerLeftARingDoesNotCloseTheNextRingsBalloon() {
  var hover = UsageHover()
  _ = hover.entered(.claude)
  hover.openElapsed(on: .claude)
  _ = hover.entered(.codex)
  #expect(hover.left(.claude) == .none)
  hover.graceElapsed()
  #expect(hover.shown == .codex)
}

@Test func aPointerFoundOutsideTheRingsClosesTheBalloonAtOnce() {
  var hover = UsageHover()
  _ = hover.entered(.opencode)
  hover.openElapsed(on: .opencode)
  hover.pointerGone()
  #expect(hover.shown == nil && hover.hovered == nil)
  // The exit report of the ring that arrives later changes nothing.
  #expect(hover.left(.opencode) == .none)
}
