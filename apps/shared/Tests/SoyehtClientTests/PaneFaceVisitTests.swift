import SoyehtProtocol
import Testing

@testable import SoyehtClient

@Test func theFaceOfAVisitIsTakenOnceAndThenOnlyThePersonChangesIt() {
  var latch = PaneFaceLatch()
  latch.take(.loading)
  #expect(latch.face(.loading) == .loading)
  latch.take(.conversation)
  // A binding lost while the person reads does not show the terminal, which would size the pane.
  latch.take(.terminal)
  #expect(latch.face(.terminal) == .conversation)
  latch.choose(.terminal)
  #expect(latch.face(.conversation) == .terminal)

  // A conversation that appears under a terminal in use waits for the person.
  var shell = PaneFaceLatch()
  shell.take(.terminal)
  #expect(shell.face(.conversation) == .terminal)
}

@Test func aSizeIsHeldOnlyByTheTerminalInFrontSizedToTheDevice() {
  func holds(_ face: PaneFace, _ choice: TerminalSizeMode, background: Bool = false) -> Bool {
    PaneFacePolicy.holdsSize(face: face, choice: choice, inBackground: background)
  }
  #expect(holds(.terminal, .fitThisScreen))
  #expect(!holds(.terminal, .followMac))
  #expect(!holds(.conversation, .fitThisScreen))
  #expect(!holds(.loading, .fitThisScreen))
  #expect(!holds(.terminal, .fitThisScreen, background: true))
}

@Test func theComposerOffersWhatCanBeTyped() {
  func state(
    _ block: RenderedInputBlock?, empty: Bool = false, running: Bool = false,
    sending: Bool = false, waiting: Bool = false
  ) -> RenderedComposerState {
    RenderedComposerState(
      keys: block, message: block, sending: sending, waiting: waiting, draftIsEmpty: empty,
      turnRunning: running)
  }
  #expect(state(nil).enabled && !state(nil).stops && state(nil).notice == nil)
  #expect(!state(nil, empty: true).enabled)
  #expect(state(nil, empty: true, running: true).stops)
  // A message that waits keeps its text in the field, and the turn it waits for can be stopped.
  let waits = state(nil, running: true, waiting: true)
  #expect(waits.stops && waits.enabled)
  #expect(!state(nil, running: true).stops, "a draft is sent, not stopped")
  for block in [
    RenderedInputBlock.disconnected, .ended, .question, .notLive, .unreportedHarness, .tooLong,
  ] {
    let refused = state(block, running: true)
    #expect(!refused.enabled && !refused.stops && refused.notice == block, "\(block)")
  }
  // A read on its way does not blink the button; a tap is refused then.
  #expect(state(.reading).enabled && state(.reading).notice == nil)
  #expect(!state(nil, sending: true).enabled, "one message at a time")
  // What blocks a message alone, an older engine say, leaves the stop key.
  let older = RenderedComposerState(
    keys: nil, message: .olderEngine, sending: false, waiting: false, draftIsEmpty: true,
    turnRunning: true)
  #expect(older.stops && older.notice == .olderEngine)
}

@MainActor @Test func closingAPaneForgetsItsFaceChoiceWithoutTouchingDisconnectOrOtherMachines()
  throws
{
  let defaults = UserDefaultsClientPreferenceStore(defaults: scratchDefaults("pane-face-forget"))
  let faces = PaneFaceStore(preferences: defaults)
  let client = EngineClient(socket: "/tmp/pane-face.sock")
  client.paneFaces = faces
  client.upsertPane(PaneLayoutFixture.pane("mine", workspace: "w", mode: .terminal))
  faces.setPrefersTerminal(true, for: "mine")
  faces.setPrefersTerminal(true, for: "other-mac")

  client.disconnect()
  #expect(faces.prefersTerminal("mine") && faces.prefersTerminal("other-mac"))

  try client.applyPaneEvent(.paneClosed, .object(["paneId": .string("mine")]))
  #expect(!faces.prefersTerminal("mine"))
  #expect(!PaneFaceStore(preferences: defaults).prefersTerminal("mine"))
  #expect(faces.prefersTerminal("other-mac"))
  #expect(PaneFaceStore(preferences: defaults).prefersTerminal("other-mac"))
}
