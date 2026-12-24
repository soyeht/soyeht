#if os(macOS)
  import AppKit
  import SoyehtProtocol
  import SwiftUI
  import Testing

  @testable import SoyehtClient

  /// "Trust this folder?" appears on its own, so a Return already on its way to a terminal or a
  /// composer can land on it. It must answer nothing.
  @MainActor @Suite struct ProjectTrustKeyTests {
    @Test func aReturnSentToTheQuestionAnswersNothing() {
      var answers: [ProjectTrustChoice] = []
      let asking = ProjectTrustAsking(answering: false, answer: { answers.append($0) })
      sendReturn(to: ProjectTrustAnswerButtons(asking: asking))
      #expect(answers.isEmpty)
    }

    /// The same Return, delivered the same way, presses a default button: the test above
    /// would see an answer.
    @Test func theSameReturnPressesADefaultButton() {
      var pressed = 0
      sendReturn(to: Button("Go") { pressed += 1 }.keyboardShortcut(.defaultAction))
      #expect(pressed == 1)
    }

    /// Hosts `view` in a window that is never shown and gives it a Return, as AppKit would: to
    /// the key equivalents first, then as a key press.
    private func sendReturn(to view: some View) {
      let window = NSWindow(
        contentRect: NSRect(x: 0, y: 0, width: 400, height: 100), styleMask: [.titled],
        backing: .buffered, defer: false)
      window.isReleasedWhenClosed = false
      window.contentView = NSHostingView(rootView: view)
      window.contentView?.layoutSubtreeIfNeeded()
      guard
        let event = NSEvent.keyEvent(
          with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0,
          windowNumber: window.windowNumber, context: nil, characters: "\r",
          charactersIgnoringModifiers: "\r", isARepeat: false, keyCode: 36)
      else {
        Issue.record("AppKit made no Return event")
        return
      }
      if !window.performKeyEquivalent(with: event) { window.sendEvent(event) }
    }
  }
#endif
