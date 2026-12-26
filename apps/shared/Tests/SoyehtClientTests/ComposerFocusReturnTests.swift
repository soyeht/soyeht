import CoreGraphics
import Testing

@testable import SoyehtClient

@Test func aPopoverGivesTheKeyboardBackOnceAsItCloses() {
  #expect(PopoverFocusReturn.isDue(wasPresented: true, isPresented: false))
  #expect(!PopoverFocusReturn.isDue(wasPresented: false, isPresented: true))
  #expect(!PopoverFocusReturn.isDue(wasPresented: true, isPresented: true))
  #expect(!PopoverFocusReturn.isDue(wasPresented: false, isPresented: false))
}

@Test func aPopoverClosedByAClickInAnotherPaneLeavesTheKeyboardThere() {
  #expect(PopoverFocusReturn.reachesComposer(of: "agent", selectedPane: "agent"))
  #expect(PopoverFocusReturn.reachesComposer(of: "agent", selectedPane: nil))
  #expect(!PopoverFocusReturn.reachesComposer(of: "agent", selectedPane: "editor"))
}

@Test func theComposerFocusReturnRunsItsActionAndIsInertOutsideAComposer() {
  var returned = 0
  ComposerFocusReturn { returned += 1 }()
  #expect(returned == 1)
  ComposerFocusReturn()()
  #expect(returned == 1)
}

@Test func aClickOutsideAMenuDrawnOverItsParentClosesItAndOneInsideDoesNot() {
  let frame = CGRect(x: 100, y: 40, width: 240, height: 120)
  #expect(!FloatingMenuDismissal.closes(clickAt: CGPoint(x: 120, y: 60), menuFrame: frame))
  #expect(FloatingMenuDismissal.closes(clickAt: CGPoint(x: 99, y: 60), menuFrame: frame))
  #expect(FloatingMenuDismissal.closes(clickAt: CGPoint(x: 120, y: 200), menuFrame: frame))
}

@MainActor @Test func theFirstSelectedAndShownComposerTakesTheKeyboardAtLaunchOnce() {
  let launch = InitialComposerFocus()
  #expect(!launch.claim(selectedAndShown: false))
  #expect(launch.claim(selectedAndShown: true))
  #expect(!launch.claim(selectedAndShown: true), "the person's later choices are their own")
}

#if os(macOS)
  @MainActor @Test func anEmptyFieldIsGivenNoCursor() {
    let caret = AgentComposerCaret()
    caret.giveBack(0, in: "")
    #expect(caret.offset(in: "") == nil)

    caret.giveBack(5, in: "hello")
    #expect(caret.offset(in: "hello") == 5)
  }
#endif
